//! grok SamplingEvent → 规范 ModelEvent。
//! 维护流式 item 序号：reasoning 兄弟项先于 assistant，与 Completed.items 对齐。
//! 不在这里做重试；Failed 只带错误与 emitted_output。
//!
//! item_index 是预测值：三种协议都先流 reasoning、再流 assistant，所以文本 delta
//! 的序号是「已见 reasoning 项 + backend tool 项」。Responses 的 backend tool 若在
//! 文本之后才出现，早先发出的 delta 不会回溯改号；终态 Completed 始终是权威。

use std::collections::HashSet;
use std::time::Duration;

use openbot_model::{
    DeltaChannel, DiagnosticKind, ErrorPhase, ModelError, ModelErrorKind, ModelEvent, ModelMetrics,
    ModelProtocol,
};
use serde_json::json;
use xai_grok_sampler::{SamplingChannel, SamplingErrorInfo, SamplingErrorKind, SamplingEvent};

use crate::convert_response;

/// 单次请求内的事件映射状态；只记录推导 item_index 所需的最小信息。
pub(crate) struct EventMapper {
    protocol: ModelProtocol,
    model: String,
    /// 终态 items 中会出现在 assistant 之前的 reasoning 项数量。
    reasoning_items: u32,
    /// Messages 的 thinking block 是否仍可接收 reasoning delta；Chat/Responses 永不关闭。
    reasoning_open: bool,
    /// 最近一个 reasoning 项的序号；narration 与之一一对应。
    current_reasoning_item: Option<u32>,
    /// 第一个文本 delta 定下的 assistant 项序号。
    text_item: Option<u32>,
    /// Responses 的 backend tool 调用在终态里排在 assistant 之前。
    backend_items: u32,
    backend_calls: HashSet<String>,
}

impl EventMapper {
    pub(crate) fn new(protocol: ModelProtocol, model: impl Into<String>) -> Self {
        Self {
            protocol,
            model: model.into(),
            reasoning_items: 0,
            reasoning_open: false,
            current_reasoning_item: None,
            text_item: None,
            backend_items: 0,
            backend_calls: HashSet::new(),
        }
    }

    pub(crate) fn map(&mut self, event: SamplingEvent, emitted_output: bool) -> Option<ModelEvent> {
        match event {
            SamplingEvent::StreamStarted { request_id, .. } => Some(ModelEvent::Started {
                request_id: request_id.as_str().to_string(),
                model: self.model.clone(),
            }),
            SamplingEvent::ResponseStarted {
                message_id,
                model,
                input_tokens,
                ..
            } => Some(ModelEvent::ResponseStarted {
                message_id: Some(message_id),
                model: Some(model),
                input_tokens: Some(input_tokens),
            }),
            SamplingEvent::ChannelToken { channel, text, .. } => {
                let item_index = match &channel {
                    SamplingChannel::Text => self.text_item_index(),
                    SamplingChannel::Reasoning => self.reasoning_delta_index(),
                    // narration 是刚结束的 thinking block 的用户可见副本，归入同一个
                    // reasoning 项；没有前序 reasoning 时退化为 0（仅展示用）。
                    SamplingChannel::Narration => self.current_reasoning_item.unwrap_or(0),
                };
                Some(ModelEvent::Delta {
                    item_index,
                    // chunk_index 是 token 序号，不是内容块序号；规范 item 的内容是
                    // 单个字符串，因此 part_index 固定为 0。
                    part_index: 0,
                    channel: map_channel(channel),
                    text,
                })
            }
            SamplingEvent::ReasoningCompleted { signature, .. } => {
                if !self.reasoning_open {
                    // ContentBlockStart 可以自带 thinking 文本而不发 delta；有
                    // signature 就说明该块会落成 Reasoning item，必须占位。
                    let index = self.reasoning_items;
                    self.reasoning_items += 1;
                    self.current_reasoning_item = Some(index);
                }
                self.reasoning_open = false;
                Some(ModelEvent::Diagnostic {
                    kind: DiagnosticKind::ReasoningSignature,
                    payload: json!({ "signature": signature }),
                })
            }
            SamplingEvent::ToolCallDelta {
                tool_index,
                id,
                name,
                arguments_delta,
                ..
            } => Some(ModelEvent::ToolCallDelta {
                tool_index,
                id,
                name,
                arguments_delta,
            }),
            SamplingEvent::BackendToolCallStarted { call_id, name, .. } => {
                if self.backend_calls.insert(call_id.clone()) {
                    self.backend_items += 1;
                }
                Some(ModelEvent::BackendToolCallStarted { call_id, name })
            }
            SamplingEvent::BackendToolCallCompleted {
                call_id,
                name,
                result,
                ..
            } => Some(ModelEvent::BackendToolCallCompleted {
                call_id,
                name,
                result,
            }),
            SamplingEvent::Completed {
                response, metrics, ..
            } => Some(ModelEvent::Completed {
                response: Box::new(convert_response::map_response(
                    self.protocol,
                    &self.model,
                    &response,
                    ModelMetrics {
                        ttft_ms: metrics.time_to_first_token_ms,
                        ttlb_ms: Some(metrics.time_to_last_byte_ms),
                        chunk_count: u64::from(metrics.chunk_count),
                    },
                )),
            }),
            SamplingEvent::Failed { error, .. } => Some(ModelEvent::Failed {
                error: map_error(error, ErrorPhase::Stream, emitted_output),
            }),
            SamplingEvent::ModelMetadata { metadata, .. } => Some(ModelEvent::Diagnostic {
                kind: DiagnosticKind::Metadata,
                payload: serde_json::to_value(metadata).unwrap_or(serde_json::Value::Null),
            }),
            SamplingEvent::DoomLoopSignals { triggers, .. } => Some(ModelEvent::Diagnostic {
                kind: DiagnosticKind::DoomLoop,
                payload: json!({ "triggers": triggers }),
            }),
            SamplingEvent::ImagesStripped {
                stripped_urls,
                reason,
                ..
            } => Some(ModelEvent::Diagnostic {
                kind: DiagnosticKind::ImagesStripped,
                payload: json!({
                    "urls": stripped_urls.iter().map(|url| url.as_ref()).collect::<Vec<_>>(),
                    "reason": format!("{reason:?}"),
                }),
            }),
            SamplingEvent::Retrying {
                attempt,
                max_retries,
                reason,
                ..
            } => Some(ModelEvent::Diagnostic {
                kind: DiagnosticKind::Other,
                payload: json!({
                    "retrying": true,
                    "attempt": attempt,
                    "max_retries": max_retries,
                    "reason": reason,
                }),
            }),
            SamplingEvent::FirstToken { .. } => None,
        }
    }

    fn text_item_index(&mut self) -> u32 {
        if let Some(index) = self.text_item {
            return index;
        }
        let index = self.reasoning_items + self.backend_items;
        self.text_item = Some(index);
        index
    }

    fn reasoning_delta_index(&mut self) -> u32 {
        if !self.reasoning_open {
            let index = self.reasoning_items;
            self.reasoning_items += 1;
            self.current_reasoning_item = Some(index);
            self.reasoning_open = true;
        }
        self.current_reasoning_item.unwrap_or(0)
    }
}

fn map_channel(channel: SamplingChannel) -> DeltaChannel {
    match channel {
        SamplingChannel::Text => DeltaChannel::Text,
        SamplingChannel::Reasoning => DeltaChannel::Reasoning,
        SamplingChannel::Narration => DeltaChannel::Narration,
    }
}

pub(crate) fn map_error(
    info: SamplingErrorInfo,
    phase: ErrorPhase,
    emitted_output: bool,
) -> ModelError {
    let kind = classify_error(&info);
    // 服务端 `x-should-retry: false` 是否决票；它不能把 401 之类标成可重试。
    let retryable = info.is_retryable && info.should_retry.unwrap_or(true);
    let provider_code = info
        .error_code
        .as_ref()
        .map(|code| code.as_str().to_string());

    ModelError {
        kind,
        message: info.message,
        phase,
        retryable,
        retry_after: info.retry_after_secs.map(Duration::from_secs),
        provider_status: info.status_code,
        provider_code,
        emitted_output,
    }
}

fn classify_error(info: &SamplingErrorInfo) -> ModelErrorKind {
    match info.kind {
        SamplingErrorKind::Auth => ModelErrorKind::Auth,
        SamplingErrorKind::RateLimited => ModelErrorKind::RateLimit,
        SamplingErrorKind::IdleTimeout => ModelErrorKind::Timeout,
        SamplingErrorKind::EmptyResponse => ModelErrorKind::EmptyResponse,
        SamplingErrorKind::MaxTokensTruncation => ModelErrorKind::Truncated,
        SamplingErrorKind::DoomLoopDetected | SamplingErrorKind::Serialization => {
            ModelErrorKind::Protocol
        }
        // 传输层错误或 SSE 断流：请求可能恢复，交给 TurnWorker 决定是否重试。
        SamplingErrorKind::Http => ModelErrorKind::Unavailable,
        SamplingErrorKind::Api => match info.status_code {
            Some(429) => ModelErrorKind::RateLimit,
            Some(401 | 403) => ModelErrorKind::Auth,
            Some(408) => ModelErrorKind::Timeout,
            Some(500..=599) => ModelErrorKind::Unavailable,
            Some(400..=499) if is_context_overflow(info) => ModelErrorKind::ContextLength,
            Some(400..=499) => ModelErrorKind::InvalidRequest,
            _ => ModelErrorKind::Protocol,
        },
    }
}

fn is_context_overflow(info: &SamplingErrorInfo) -> bool {
    if info
        .error_code
        .as_ref()
        .is_some_and(|code| code.is_size_overflow())
    {
        return true;
    }
    let message = info.message.to_ascii_lowercase();
    message.contains("context length") || message.contains("context_length")
}

#[cfg(test)]
#[path = "convert_event_test.rs"]
mod tests;
