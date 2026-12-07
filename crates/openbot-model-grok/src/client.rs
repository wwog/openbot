//! GrokModel：SamplingClient 生命周期、能力预检、事件映射。
//! 只做单次请求；重试、预算和 turn 状态归 TurnWorker。
//! 总超时覆盖建连与整个事件流；取消在消费者仍读取时发唯一 Failed(Cancelled)。
//! 所有错误都不包含 api_key。

use std::fmt;
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::{Stream, StreamExt, stream};
use openbot_model::{
    ErrorPhase, ModelCapabilities, ModelConfig, ModelError, ModelErrorKind, ModelEvent,
    ModelEventStream, ModelItem, ModelProtocol, ModelProvider, ModelRequest,
};
use tokio_util::sync::CancellationToken;
use xai_grok_sampler::{
    RequestId, SamplingClient, SamplingErrorInfo, SamplingEvent, stream_chat_completions,
    stream_messages, stream_responses,
};
use xai_grok_sampling_types::SamplingError;

use crate::capabilities;
use crate::convert_event;
use crate::convert_request;

/// 适配层错误。`String` 只保存可展示信息，不保存密钥。
#[derive(Debug, thiserror::Error)]
pub enum GrokModelError {
    #[error("config: {0}")]
    Config(String),
    #[error("sampler: {0}")]
    Sampler(String),
    #[error("request: {0}")]
    Request(String),
}

/// 一个模型端点。
pub struct GrokModel {
    client: SamplingClient,
    capabilities: ModelCapabilities,
    model: String,
    max_tokens: Option<u32>,
    temperature: Option<f32>,
    idle_timeout: Duration,
    total_timeout: Duration,
}

impl fmt::Debug for GrokModel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GrokModel")
            .field("protocol", &self.capabilities.protocol)
            .field("model", &self.model)
            .field("max_tokens", &self.max_tokens)
            .field("temperature", &self.temperature)
            .field("idle_timeout", &self.idle_timeout)
            .field("total_timeout", &self.total_timeout)
            .finish_non_exhaustive()
    }
}

impl GrokModel {
    pub fn new(config: ModelConfig) -> Result<Self, GrokModelError> {
        let model = config.model.clone();
        let max_tokens = config.max_tokens;
        let temperature = config.temperature;
        let idle_timeout = config.idle_timeout;
        let total_timeout = config.total_timeout;
        let capabilities = capabilities::capabilities(&config);
        let sampler = crate::config::sampler_config(&config)
            .map_err(|error| GrokModelError::Config(error.to_string()))?;
        let client = SamplingClient::new(sampler)
            .map_err(|error| GrokModelError::Sampler(error.to_string()))?;
        Ok(Self {
            client,
            capabilities,
            model,
            max_tokens,
            temperature,
            idle_timeout,
            total_timeout,
        })
    }

    #[must_use]
    pub fn protocol(&self) -> ModelProtocol {
        self.capabilities.protocol
    }

    #[must_use]
    pub fn model(&self) -> &str {
        &self.model
    }

    fn preflight(&self, request: &ModelRequest) -> Result<(), ModelError> {
        if !request.tools.is_empty() && !self.capabilities.tool_calls {
            return Err(unsupported("tool_calls"));
        }
        if let Some(choice) = &request.tool_choice
            && !self.capabilities.tool_choice_modes.supports(choice)
        {
            return Err(unsupported("tool_choice"));
        }
        if !request.hosted_tools.is_empty()
            && !hosted_tools_supported(&self.capabilities, &request.hosted_tools)
        {
            return Err(unsupported("hosted_tools"));
        }
        if request.response_format.is_some()
            && !(self.capabilities.structured_output.native
                || self.capabilities.structured_output.via_tool)
        {
            return Err(unsupported("structured_output"));
        }
        if !self.capabilities.images && request.items.iter().any(item_has_image) {
            return Err(unsupported("images"));
        }
        Ok(())
    }
}

#[async_trait]
impl ModelProvider for GrokModel {
    fn capabilities(&self) -> &ModelCapabilities {
        &self.capabilities
    }

    async fn stream(
        &self,
        request: ModelRequest,
        cancel: CancellationToken,
    ) -> Result<ModelEventStream, ModelError> {
        if cancel.is_cancelled() {
            return Ok(single_event_stream(ModelEvent::Failed {
                error: cancelled_error(false),
            }));
        }
        self.preflight(&request)?;

        // 请求级 deadline 只能收紧 client 的 total_timeout；放松会把预算交给调用方，
        // 与 ModelConfig 的单请求上限冲突。
        let total_timeout = request
            .metadata
            .deadline
            .map_or(self.total_timeout, |deadline| {
                deadline.min(self.total_timeout)
            });
        let deadline = tokio::time::Instant::now() + total_timeout;
        let diagnostics = convert_request::degraded_diagnostics(&request, &self.capabilities);
        let conversation = convert_request::build_request(
            &self.model,
            self.capabilities.protocol,
            self.max_tokens,
            self.temperature,
            request,
        )
        .map_err(|error| {
            ModelError::new(
                ModelErrorKind::InvalidRequest,
                ErrorPhase::Preflight,
                error.to_string(),
            )
        })?;

        let request_id = RequestId::random();
        let idle_timeout = self.idle_timeout;
        let events: std::pin::Pin<Box<dyn Stream<Item = SamplingEvent> + Send>> =
            match self.capabilities.protocol {
                ModelProtocol::ChatCompletions => {
                    let (raw, metadata) = with_deadline(
                        deadline,
                        total_timeout,
                        self.client.conversation_stream(conversation),
                    )
                    .await?;
                    Box::pin(stream_chat_completions(
                        raw,
                        metadata,
                        request_id,
                        idle_timeout,
                    ))
                }
                ModelProtocol::Messages => {
                    let (raw, metadata) = with_deadline(
                        deadline,
                        total_timeout,
                        self.client.conversation_stream_messages(conversation),
                    )
                    .await?;
                    Box::pin(stream_messages(raw, metadata, request_id, idle_timeout))
                }
                ModelProtocol::Responses => {
                    let (raw, metadata, doom_loop) = with_deadline(
                        deadline,
                        total_timeout,
                        self.client.conversation_stream_responses(conversation),
                    )
                    .await?;
                    Box::pin(stream_responses(
                        raw,
                        metadata,
                        request_id,
                        idle_timeout,
                        doom_loop,
                    ))
                }
            };

        let protocol = self.capabilities.protocol;
        let emitted = Arc::new(AtomicBool::new(false));
        let mut mapper = convert_event::EventMapper::new(protocol, self.model.clone());
        let emitted_for_map = Arc::clone(&emitted);
        let mapped = events.filter_map(move |event| {
            let already_emitted = emitted_for_map.load(Ordering::Relaxed);
            let mapped = mapper.map(event, already_emitted);
            if matches!(
                mapped,
                Some(
                    ModelEvent::Delta { .. }
                        | ModelEvent::ToolCallDelta { .. }
                        | ModelEvent::BackendToolCallStarted { .. }
                )
            ) {
                emitted_for_map.store(true, Ordering::Relaxed);
            }
            std::future::ready(mapped)
        });
        // 降级诊断在请求发出前已知，先于 Started 送达；它们不是会话内容。
        let mapped = stream::iter(diagnostics).chain(mapped);
        Ok(guarded_stream(
            Box::pin(mapped),
            deadline,
            cancel,
            total_timeout,
            emitted,
        ))
    }
}

/// 建连也受总超时约束；HTTP 状态错误在流创建前返回 Err。
async fn with_deadline<T, F>(
    deadline: tokio::time::Instant,
    total_timeout: Duration,
    future: F,
) -> Result<T, ModelError>
where
    F: Future<Output = Result<T, SamplingError>>,
{
    match tokio::time::timeout_at(deadline, future).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => Err(sampler_error(error)),
        Err(_) => Err(total_timeout_error(
            ErrorPhase::Connect,
            total_timeout,
            false,
        )),
    }
}

/// 流包装：唯一终态、取消、总超时。
///
/// 取消优先于已就绪的事件，保证取消触发后不再向消费者发 delta；
/// 若 Completed/Failed 已经送达，则 terminal 置位，之后不再发任何事件。
struct GuardState {
    inner: Option<ModelEventStream>,
    deadline: tokio::time::Instant,
    cancel: CancellationToken,
    total_timeout: Duration,
    emitted: Arc<AtomicBool>,
    terminal: bool,
}

fn guarded_stream(
    inner: ModelEventStream,
    deadline: tokio::time::Instant,
    cancel: CancellationToken,
    total_timeout: Duration,
    emitted: Arc<AtomicBool>,
) -> ModelEventStream {
    let state = GuardState {
        inner: Some(inner),
        deadline,
        cancel,
        total_timeout,
        emitted,
        terminal: false,
    };
    Box::pin(stream::unfold(state, next_guarded_event))
}

async fn next_guarded_event(mut state: GuardState) -> Option<(ModelEvent, GuardState)> {
    if state.terminal {
        return None;
    }
    let mut inner = state.inner.take()?;

    enum Outcome {
        Event(ModelEvent),
        End,
        Cancelled,
        TimedOut,
    }

    let outcome = tokio::select! {
        biased;
        _ = state.cancel.cancelled() => Outcome::Cancelled,
        result = tokio::time::timeout_at(state.deadline, inner.next()) => match result {
            Ok(Some(event)) => Outcome::Event(event),
            Ok(None) => Outcome::End,
            Err(_) => Outcome::TimedOut,
        },
    };

    match outcome {
        Outcome::Event(event) => {
            let terminal = matches!(
                event,
                ModelEvent::Completed { .. } | ModelEvent::Failed { .. }
            );
            state.terminal = terminal;
            if !terminal {
                state.inner = Some(inner);
            }
            Some((event, state))
        }
        Outcome::Cancelled => {
            state.terminal = true;
            let emitted_output = state.emitted.load(Ordering::Relaxed);
            Some((
                ModelEvent::Failed {
                    error: cancelled_error(emitted_output),
                },
                state,
            ))
        }
        Outcome::TimedOut => {
            state.terminal = true;
            let emitted_output = state.emitted.load(Ordering::Relaxed);
            Some((
                ModelEvent::Failed {
                    error: total_timeout_error(
                        ErrorPhase::Stream,
                        state.total_timeout,
                        emitted_output,
                    ),
                },
                state,
            ))
        }
        Outcome::End => {
            state.terminal = true;
            // L2 transform 保证每个请求恰好一个终态；走到这里说明上游违约，
            // 必须补一个失败终态，不能让消费者永远等待。
            let mut error = ModelError::new(
                ModelErrorKind::Protocol,
                ErrorPhase::Finalize,
                "model stream ended without a terminal event",
            );
            error.emitted_output = state.emitted.load(Ordering::Relaxed);
            Some((ModelEvent::Failed { error }, state))
        }
    }
}

fn single_event_stream(event: ModelEvent) -> ModelEventStream {
    Box::pin(stream::iter([event]))
}

fn sampler_error(error: SamplingError) -> ModelError {
    let phase = match &error {
        SamplingError::Api { .. } | SamplingError::Auth { .. } => ErrorPhase::Headers,
        SamplingError::InvalidConfiguration(_)
        | SamplingError::MtlsConfiguration(_)
        | SamplingError::Serialization(_) => ErrorPhase::Preflight,
        _ => ErrorPhase::Connect,
    };
    let mut mapped = convert_event::map_error(SamplingErrorInfo::from(&error), phase, false);
    // SamplingErrorInfo 不带 reqwest 的超时标记；这里补回准确的 Timeout 分类。
    if matches!(&error, SamplingError::Http(err) if err.is_timeout()) {
        mapped.kind = ModelErrorKind::Timeout;
    }
    if matches!(
        &error,
        SamplingError::InvalidConfiguration(_) | SamplingError::MtlsConfiguration(_)
    ) {
        mapped.kind = ModelErrorKind::InvalidRequest;
    }
    mapped
}

fn total_timeout_error(
    phase: ErrorPhase,
    total_timeout: Duration,
    emitted_output: bool,
) -> ModelError {
    let mut error = ModelError::new(
        ModelErrorKind::Timeout,
        phase,
        format!("model request exceeded total timeout of {total_timeout:?}"),
    );
    error.retryable = true;
    error.emitted_output = emitted_output;
    error
}

fn cancelled_error(emitted_output: bool) -> ModelError {
    let mut error = ModelError::new(
        ModelErrorKind::Cancelled,
        ErrorPhase::Stream,
        "model request cancelled",
    );
    error.emitted_output = emitted_output;
    error
}

fn unsupported(feature: &str) -> ModelError {
    ModelError::new(
        ModelErrorKind::UnsupportedCapability,
        ErrorPhase::Preflight,
        format!("unsupported capability: {feature}"),
    )
}

fn hosted_tools_supported(
    capabilities: &ModelCapabilities,
    tools: &[openbot_model::HostedTool],
) -> bool {
    tools.iter().all(|tool| match tool {
        openbot_model::HostedTool::WebSearch { .. } => capabilities.hosted_tools.web_search,
        openbot_model::HostedTool::XSearch => capabilities.hosted_tools.x_search,
        openbot_model::HostedTool::CodeInterpreter => capabilities.hosted_tools.code_interpreter,
        openbot_model::HostedTool::ToolSearch => capabilities.hosted_tools.tool_search,
    })
}

fn item_has_image(item: &ModelItem) -> bool {
    match item {
        ModelItem::User { parts } | ModelItem::ToolResult { parts, .. } => parts
            .iter()
            .any(|part| matches!(part, openbot_model::ContentPart::Image { .. })),
        _ => false,
    }
}

#[cfg(test)]
#[path = "client_test.rs"]
mod tests;
