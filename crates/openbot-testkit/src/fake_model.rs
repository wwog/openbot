//! 脚本化模型：每次 stream 消费一个 exchange，用于 actor/worker 的确定性测试。
//! `Hang` exchange 只在取消时发 Failed(Cancelled)，用来验证取消不泄漏。
//! 不负责工具执行或真实网络；真实 adapter 在 openbot-model-grok。

use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use std::task::{Context, Poll};

use async_trait::async_trait;
use futures_util::{Stream, StreamExt, stream};
use openbot_model::{
    ErrorPhase, HostedToolMask, ModelCapabilities, ModelError, ModelErrorKind, ModelEvent,
    ModelProvider, ModelRequest, ModelResponse, ModelUsage, PromptCacheSupport, ReasoningSupport,
    StopReason, StructuredOutputSupport, ToolChoiceModes,
};
use tokio_util::sync::CancellationToken;

/// 一次模型调用的脚本。
#[derive(Clone, Debug)]
pub enum FakeExchange {
    /// 按顺序发出事件；调用方负责保证恰好一个终态。
    Events(Vec<ModelEvent>),
    /// 发出 Started 后挂起，直到 cancel 触发才发 Failed(Cancelled)。
    Hang,
    /// 建流前错误；`stream()` 直接返回 Err。
    PreflightError(ModelError),
    /// 先发事件，再发 Failed(error)；用于验证首 token 后不重试。
    StreamError {
        before: Vec<ModelEvent>,
        error: ModelError,
    },
    /// 流被 poll 时 panic；用于验证 worker panic 隔离与终态恰好一次。
    Panic,
}

impl FakeExchange {
    /// 成功响应：Started + Completed，不产生 delta。
    #[must_use]
    pub fn completed(response: ModelResponse) -> Self {
        Self::Events(vec![
            ModelEvent::Started {
                request_id: "fake".to_owned(),
                model: response
                    .message_id
                    .clone()
                    .unwrap_or_else(|| "fake-model".to_owned()),
            },
            ModelEvent::Completed {
                response: Box::new(response),
            },
        ])
    }

    /// 流式文本响应：按字符发 TextDelta，再发 Completed。
    #[must_use]
    pub fn text_deltas(text: &str, response: ModelResponse) -> Self {
        let mut events = vec![ModelEvent::Started {
            request_id: "fake".to_owned(),
            model: "fake-model".to_owned(),
        }];
        for chunk in text.chars().map(String::from) {
            events.push(ModelEvent::Delta {
                item_index: 0,
                part_index: 0,
                channel: openbot_model::DeltaChannel::Text,
                text: chunk,
            });
        }
        events.push(ModelEvent::Completed {
            response: Box::new(response),
        });
        Self::Events(events)
    }
}

/// 脚本化模型 provider。
pub struct FakeModelProvider {
    capabilities: ModelCapabilities,
    exchanges: Mutex<VecDeque<FakeExchange>>,
    requests: Mutex<Vec<ModelRequest>>,
}

impl std::fmt::Debug for FakeModelProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FakeModelProvider")
            .field("model", &self.capabilities.model)
            .finish_non_exhaustive()
    }
}

impl FakeModelProvider {
    #[must_use]
    pub fn new(capabilities: ModelCapabilities, exchanges: Vec<FakeExchange>) -> Self {
        Self {
            capabilities,
            exchanges: Mutex::new(exchanges.into()),
            requests: Mutex::new(Vec::new()),
        }
    }

    /// 单次文本响应，能力表使用 `fake_capabilities()`。
    #[must_use]
    pub fn single_text(text: &str) -> Self {
        Self::new(
            fake_capabilities(),
            vec![FakeExchange::completed(response_with_text(text))],
        )
    }

    pub fn push(&self, exchange: FakeExchange) {
        self.exchanges
            .lock()
            .expect("fake model exchanges poisoned")
            .push_back(exchange);
    }

    /// 已收到的请求；测试用断言工具目录/会话顺序。
    #[must_use]
    pub fn requests(&self) -> Vec<ModelRequest> {
        self.requests
            .lock()
            .expect("fake model requests poisoned")
            .clone()
    }

    fn next_exchange(&self, request: ModelRequest) -> FakeExchange {
        self.requests
            .lock()
            .expect("fake model requests poisoned")
            .push(request);
        self.exchanges
            .lock()
            .expect("fake model exchanges poisoned")
            .pop_front()
            .unwrap_or_else(|| {
                FakeExchange::PreflightError(ModelError::new(
                    ModelErrorKind::Internal,
                    ErrorPhase::Preflight,
                    "fake model has no scripted exchange left",
                ))
            })
    }
}

#[async_trait]
impl ModelProvider for FakeModelProvider {
    fn capabilities(&self) -> &ModelCapabilities {
        &self.capabilities
    }

    async fn stream(
        &self,
        request: ModelRequest,
        cancel: CancellationToken,
    ) -> Result<openbot_model::ModelEventStream, ModelError> {
        match self.next_exchange(request) {
            FakeExchange::Events(events) => Ok(Box::pin(stream::iter(events))),
            FakeExchange::Hang => Ok(Box::pin(HangStream::new(cancel))),
            FakeExchange::PreflightError(error) => Err(error),
            FakeExchange::StreamError { before, error } => {
                let events = before
                    .into_iter()
                    .chain(std::iter::once(ModelEvent::Failed { error }))
                    .collect::<Vec<_>>();
                Ok(Box::pin(stream::iter(events)))
            }
            FakeExchange::Panic => Ok(Box::pin(PanicStream)),
        }
    }
}

struct PanicStream;

impl Stream for PanicStream {
    type Item = ModelEvent;

    fn poll_next(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        panic!("fake model stream panicked");
    }
}

struct HangStream {
    cancel: CancellationToken,
    stage: HangStage,
    cancelled: Option<Pin<Box<dyn Future<Output = ()> + Send>>>,
}

enum HangStage {
    Start,
    Waiting,
    EmitCancelled,
    Done,
}

impl HangStream {
    fn new(cancel: CancellationToken) -> Self {
        Self {
            cancel,
            stage: HangStage::Start,
            cancelled: None,
        }
    }
}

impl Stream for HangStream {
    type Item = ModelEvent;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        loop {
            match this.stage {
                HangStage::Start => {
                    this.stage = HangStage::Waiting;
                    return Poll::Ready(Some(ModelEvent::Started {
                        request_id: "fake-hang".to_owned(),
                        model: "fake-model".to_owned(),
                    }));
                }
                HangStage::Waiting => {
                    if this.cancel.is_cancelled() {
                        this.stage = HangStage::EmitCancelled;
                        continue;
                    }
                    if this.cancelled.is_none() {
                        let token = this.cancel.clone();
                        this.cancelled = Some(Box::pin(async move { token.cancelled().await }));
                    }
                    let future = this
                        .cancelled
                        .as_mut()
                        .expect("cancelled future was just installed");
                    match future.as_mut().poll(cx) {
                        Poll::Ready(()) => {
                            this.stage = HangStage::EmitCancelled;
                            continue;
                        }
                        Poll::Pending => return Poll::Pending,
                    }
                }
                HangStage::EmitCancelled => {
                    this.stage = HangStage::Done;
                    return Poll::Ready(Some(ModelEvent::Failed {
                        error: ModelError::new(
                            ModelErrorKind::Cancelled,
                            ErrorPhase::Stream,
                            "cancelled by test",
                        ),
                    }));
                }
                HangStage::Done => return Poll::Ready(None),
            }
        }
    }
}

/// 测试用能力表：支持工具、图片、多个 system，不支持 hosted tool。
#[must_use]
pub fn fake_capabilities() -> ModelCapabilities {
    ModelCapabilities {
        protocol: openbot_model::ModelProtocol::ChatCompletions,
        model: "fake-model".to_owned(),
        streaming: true,
        tool_calls: true,
        streaming_tool_calls: true,
        parallel_tool_calls: true,
        tool_choice_modes: ToolChoiceModes {
            auto: true,
            none: true,
            required: true,
            named: true,
        },
        freeform_tools: false,
        tool_namespaces: false,
        tool_search: false,
        reasoning: ReasoningSupport::default(),
        images: true,
        hosted_tools: HostedToolMask::default(),
        structured_output: StructuredOutputSupport::default(),
        prompt_cache: PromptCacheSupport::default(),
        multiple_system: true,
        max_context_tokens: 128_000,
        max_output_tokens: 8_192,
    }
}

/// 构造一个纯文本终态响应。
#[must_use]
pub fn response_with_text(text: impl Into<String>) -> ModelResponse {
    ModelResponse {
        items: vec![openbot_model::ModelItem::assistant(text, Vec::new())],
        stop: StopReason::EndTurn,
        stop_message: None,
        raw_stop_reason: Some("stop".to_owned()),
        stop_sequence: None,
        message_id: Some("msg_fake".to_owned()),
        usage: Some(ModelUsage {
            prompt_tokens: 10,
            completion_tokens: 5,
            total_tokens: 15,
            reasoning_tokens: 0,
            cached_prompt_tokens: 0,
            cache_creation_prompt_tokens: 0,
        }),
        cost_usd_ticks: None,
        metrics: openbot_model::ModelMetrics::default(),
        provider_state: None,
    }
}

/// 构造一个工具调用响应。
#[must_use]
pub fn response_with_tool_calls(calls: Vec<openbot_model::ModelToolCall>) -> ModelResponse {
    let mut response = response_with_text("");
    response.items = vec![openbot_model::ModelItem::assistant("", calls)];
    response.stop = StopReason::ToolUse;
    response.raw_stop_reason = Some("tool_calls".to_owned());
    response
}

/// 等待流结束并收集事件；测试里用于断言终态。
pub async fn collect_events(mut stream: openbot_model::ModelEventStream) -> Vec<ModelEvent> {
    let mut events = Vec::new();
    while let Some(event) = stream.next().await {
        events.push(event);
    }
    events
}

#[cfg(test)]
#[path = "fake_model_test.rs"]
mod tests;
