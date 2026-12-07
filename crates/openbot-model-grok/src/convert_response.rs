//! grok ConversationResponse → 规范 ModelResponse。
//! 保留 reasoning/backend tool 的 provider_state；输出顺序不变。
//! 不接受输入侧 item（System/User/ToolResult）混进终态。

use openbot_model::{
    ModelItem, ModelMetrics, ModelResponse, ModelToolCall, ModelUsage, ProviderState, StopReason,
};
use xai_grok_sampling_types::{
    ConversationItem, ConversationResponse, StopReason as GrokStopReason, TokenUsage,
};

use crate::capabilities::ADAPTER_VERSION;

pub(crate) fn map_response(
    protocol: openbot_model::ModelProtocol,
    model: &str,
    response: &ConversationResponse,
    metrics: ModelMetrics,
) -> ModelResponse {
    let mut items = Vec::with_capacity(response.items.len());
    for item in &response.items {
        match item {
            ConversationItem::Assistant(assistant) => {
                items.push(ModelItem::Assistant {
                    content: assistant.content.to_string(),
                    tool_calls: assistant
                        .tool_calls
                        .iter()
                        .map(|call| ModelToolCall {
                            id: call.id.to_string(),
                            name: call.name.clone(),
                            arguments: call.arguments.to_string(),
                        })
                        .collect(),
                    provider_state: None,
                });
            }
            ConversationItem::Reasoning(reasoning) => {
                items.push(ModelItem::Reasoning {
                    text: xai_grok_sampling_types::reasoning_item_text(reasoning),
                    signature: reasoning.encrypted_content.clone(),
                    provider_state: serde_json::to_value(reasoning).ok().map(|payload| {
                        ProviderState::new(
                            protocol,
                            model,
                            ADAPTER_VERSION,
                            "reasoning_item",
                            payload,
                        )
                    }),
                });
            }
            ConversationItem::BackendToolCall(backend) => {
                if let Ok(payload) = serde_json::to_value(backend) {
                    items.push(ModelItem::BackendToolCall {
                        provider_state: ProviderState::new(
                            protocol,
                            model,
                            ADAPTER_VERSION,
                            "backend_tool_call",
                            payload,
                        ),
                    });
                }
            }
            ConversationItem::System(_)
            | ConversationItem::User(_)
            | ConversationItem::ToolResult(_) => {}
        }
    }

    ModelResponse {
        items,
        stop: map_stop(response.stop_reason),
        stop_message: response.stop_message.clone(),
        raw_stop_reason: response.raw_stop_reason.clone(),
        stop_sequence: response.stop_sequence.clone(),
        message_id: response.message_id.clone(),
        usage: response.usage.as_ref().map(map_usage),
        cost_usd_ticks: response.cost_usd_ticks,
        metrics,
        provider_state: None,
    }
}

fn map_stop(stop: Option<GrokStopReason>) -> StopReason {
    match stop {
        Some(GrokStopReason::Stop) => StopReason::EndTurn,
        Some(GrokStopReason::ToolCalls) => StopReason::ToolUse,
        Some(GrokStopReason::Length) => StopReason::MaxTokens,
        Some(GrokStopReason::ContentFilter) => StopReason::ContentFilter,
        None => StopReason::Unknown,
    }
}

fn map_usage(usage: &TokenUsage) -> ModelUsage {
    ModelUsage {
        prompt_tokens: usage.prompt_tokens,
        completion_tokens: usage.completion_tokens,
        total_tokens: usage.total_tokens,
        reasoning_tokens: usage.reasoning_tokens,
        cached_prompt_tokens: usage.cached_prompt_tokens,
        cache_creation_prompt_tokens: usage.cache_creation_prompt_tokens,
    }
}

#[cfg(test)]
#[path = "convert_response_test.rs"]
mod tests;
