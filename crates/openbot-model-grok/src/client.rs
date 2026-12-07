//! GrokModel：SamplingClient 生命周期、能力预检、事件映射。
//! 只做单次请求；重试、预算和 turn 状态归 TurnWorker。
//! 所有错误都不包含 api_key。

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::{Stream, StreamExt};
use openbot_model::{
    ErrorPhase, ModelCapabilities, ModelConfig, ModelError, ModelErrorKind, ModelEvent,
    ModelEventStream, ModelItem, ModelProtocol, ModelProvider, ModelRequest,
};
use tokio_util::sync::CancellationToken;
use xai_grok_sampler::{
    RequestId, SamplingClient, SamplingEvent, stream_chat_completions, stream_messages,
    stream_responses,
};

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
}

impl fmt::Debug for GrokModel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GrokModel")
            .field("protocol", &self.capabilities.protocol)
            .field("model", &self.model)
            .field("max_tokens", &self.max_tokens)
            .field("temperature", &self.temperature)
            .finish_non_exhaustive()
    }
}

impl GrokModel {
    pub fn new(config: ModelConfig) -> Result<Self, GrokModelError> {
        let model = config.model.clone();
        let max_tokens = config.max_tokens;
        let temperature = config.temperature;
        let idle_timeout = config.idle_timeout;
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
        self.preflight(&request)?;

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
                    let (raw, metadata) = self
                        .client
                        .conversation_stream(conversation)
                        .await
                        .map_err(sampler_error)?;
                    Box::pin(stream_chat_completions(
                        raw,
                        metadata,
                        request_id,
                        idle_timeout,
                    ))
                }
                ModelProtocol::Messages => {
                    let (raw, metadata) = self
                        .client
                        .conversation_stream_messages(conversation)
                        .await
                        .map_err(sampler_error)?;
                    Box::pin(stream_messages(raw, metadata, request_id, idle_timeout))
                }
                ModelProtocol::Responses => {
                    let (raw, metadata, doom_loop) = self
                        .client
                        .conversation_stream_responses(conversation)
                        .await
                        .map_err(sampler_error)?;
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
        let model = self.model.clone();
        let emitted = Arc::new(AtomicBool::new(false));
        let cancelled = events.take_until(cancel.cancelled_owned());
        let mapped = futures_util::StreamExt::map(cancelled, move |event| {
            let already_emitted = emitted.load(Ordering::Relaxed);
            let mapped = convert_event::map_event(event, protocol, &model, already_emitted);
            if matches!(
                mapped,
                Some(ModelEvent::Delta { .. } | ModelEvent::ToolCallDelta { .. })
            ) {
                emitted.store(true, Ordering::Relaxed);
            }
            mapped
        });
        let mapped = futures_util::StreamExt::filter_map(mapped, |event| async move { event });

        Ok(Box::pin(mapped))
    }
}

fn sampler_error(error: xai_grok_sampling_types::SamplingError) -> ModelError {
    ModelError::new(
        ModelErrorKind::Unavailable,
        ErrorPhase::Connect,
        error.to_string(),
    )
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
