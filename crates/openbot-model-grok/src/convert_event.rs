//! grok SamplingEvent → 规范 ModelEvent。
//! 保留 text/reasoning/narration 的通道、tool delta 和 backend tool 事件。
//! 不在这里做重试；Failed 只带错误与 emitted_output。

use std::time::Duration;

use openbot_model::{
    DeltaChannel, DiagnosticKind, ErrorPhase, ModelError, ModelErrorKind, ModelEvent, ModelMetrics,
};
use serde_json::json;
use xai_grok_sampler::{SamplingChannel, SamplingErrorInfo, SamplingErrorKind, SamplingEvent};

use crate::convert_response;

pub(crate) fn map_event(
    event: SamplingEvent,
    protocol: openbot_model::ModelProtocol,
    model: &str,
    emitted_output: bool,
) -> Option<ModelEvent> {
    match event {
        SamplingEvent::StreamStarted { request_id, .. } => Some(ModelEvent::Started {
            request_id: request_id.as_str().to_string(),
            model: model.to_string(),
        }),
        SamplingEvent::ResponseStarted {
            message_id,
            model: event_model,
            input_tokens,
            ..
        } => Some(ModelEvent::ResponseStarted {
            message_id: Some(message_id),
            model: Some(event_model),
            input_tokens: Some(input_tokens),
        }),
        SamplingEvent::ChannelToken {
            channel,
            text,
            chunk_index,
            ..
        } => Some(ModelEvent::Delta {
            item_index: 0,
            part_index: u32::try_from(chunk_index).unwrap_or(u32::MAX),
            channel: map_channel(channel),
            text,
        }),
        SamplingEvent::ReasoningCompleted { signature, .. } => Some(ModelEvent::Diagnostic {
            kind: DiagnosticKind::ReasoningSignature,
            payload: json!({ "signature": signature }),
        }),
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
                protocol,
                model,
                &response,
                ModelMetrics {
                    ttft_ms: metrics.time_to_first_token_ms,
                    ttlb_ms: Some(metrics.time_to_last_byte_ms),
                    chunk_count: u64::from(metrics.chunk_count),
                },
            )),
        }),
        SamplingEvent::Failed { error, .. } => Some(ModelEvent::Failed {
            error: map_error(error, emitted_output),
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

fn map_channel(channel: SamplingChannel) -> DeltaChannel {
    match channel {
        SamplingChannel::Text => DeltaChannel::Text,
        SamplingChannel::Reasoning => DeltaChannel::Reasoning,
        SamplingChannel::Narration => DeltaChannel::Narration,
    }
}

fn map_error(info: SamplingErrorInfo, emitted_output: bool) -> ModelError {
    let kind = match info.kind {
        SamplingErrorKind::Auth => ModelErrorKind::Auth,
        SamplingErrorKind::RateLimited => ModelErrorKind::RateLimit,
        SamplingErrorKind::IdleTimeout => ModelErrorKind::Timeout,
        SamplingErrorKind::EmptyResponse => ModelErrorKind::EmptyResponse,
        SamplingErrorKind::MaxTokensTruncation => ModelErrorKind::Truncated,
        SamplingErrorKind::DoomLoopDetected => ModelErrorKind::Protocol,
        SamplingErrorKind::Serialization => ModelErrorKind::Protocol,
        SamplingErrorKind::Api => ModelErrorKind::InvalidRequest,
        SamplingErrorKind::Http => match info.status_code {
            Some(429) => ModelErrorKind::RateLimit,
            Some(401 | 403) => ModelErrorKind::Auth,
            Some(status) if status >= 500 => ModelErrorKind::Unavailable,
            _ => ModelErrorKind::InvalidRequest,
        },
    };

    ModelError {
        kind,
        message: info.message,
        phase: ErrorPhase::Stream,
        retryable: info.is_retryable,
        retry_after: info.retry_after_secs.map(Duration::from_secs),
        provider_status: info.status_code,
        provider_code: info.error_code.map(|code| format!("{code:?}")),
        emitted_output,
    }
}

#[cfg(test)]
#[path = "convert_event_test.rs"]
mod tests;
