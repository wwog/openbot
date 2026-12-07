//! ModelRequest → ConversationRequest，以及 SamplingEvent → ModelEvent。
//! 只做结构映射；网络、重试和取消由 client / 上层负责。
//! 保留 provider 的 reasoning 与 tool-call 增量，不做内容解释。

use std::sync::Arc;

use openbot_model::{ChatRole, ModelEvent, ModelRequest, ModelToolCall, ModelUsage, ToolChoice};
use xai_grok_sampler::{SamplingChannel, SamplingEvent};
use xai_grok_sampling_types::{
    AssistantItem, ContentPart, ConversationItem, ConversationRequest, ConversationToolChoice,
    LengthPolicy, SyntheticReason, SystemItem, TokenUsage, ToolCall as SamplerToolCall,
    ToolResultItem, ToolSpec as SamplerToolSpec, UserItem,
};

/// 请求映射错误。
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ConvertError {
    #[error("more than one system message")]
    MultipleSystem,
    #[error("tool message is missing tool_call_id")]
    MissingToolCallId,
}

pub(crate) fn build_request(
    model: &str,
    max_tokens: Option<u32>,
    temperature: Option<f32>,
    request: ModelRequest,
) -> Result<ConversationRequest, ConvertError> {
    let ModelRequest {
        system,
        messages,
        tools,
        tool_choice,
        max_tokens: request_max_tokens,
        temperature: request_temperature,
    } = request;
    let max_output_tokens = request_max_tokens.or(max_tokens);
    let temperature = request_temperature.or(temperature);

    let mut items = Vec::with_capacity(messages.len() + 1);
    let mut system_seen = false;

    if let Some(system) = system {
        items.push(ConversationItem::System(SystemItem {
            content: Arc::from(system),
            synthetic_reason: SyntheticReason::primary(),
        }));
        system_seen = true;
    }

    for message in messages {
        match message.role {
            ChatRole::System => {
                if system_seen {
                    return Err(ConvertError::MultipleSystem);
                }
                system_seen = true;
                items.push(ConversationItem::System(SystemItem {
                    content: Arc::from(message.content),
                    synthetic_reason: SyntheticReason::primary(),
                }));
            }
            ChatRole::User => {
                items.push(ConversationItem::User(UserItem {
                    content: vec![ContentPart::Text {
                        text: Arc::from(message.content),
                    }],
                    ..UserItem::default()
                }));
            }
            ChatRole::Assistant => {
                items.push(ConversationItem::Assistant(AssistantItem {
                    content: Arc::from(message.content),
                    tool_calls: message
                        .tool_calls
                        .into_iter()
                        .map(|call| SamplerToolCall {
                            id: Arc::from(call.id),
                            name: call.name,
                            arguments: Arc::from(call.arguments),
                        })
                        .collect(),
                    model_id: None,
                    model_fingerprint: None,
                    reasoning_effort: None,
                }));
            }
            ChatRole::Tool => {
                let tool_call_id = message
                    .tool_call_id
                    .ok_or(ConvertError::MissingToolCallId)?;
                items.push(ConversationItem::ToolResult(ToolResultItem {
                    tool_call_id,
                    content: Arc::from(message.content),
                    images: Vec::new(),
                }));
            }
        }
    }

    let tools = tools
        .into_iter()
        .map(|tool| SamplerToolSpec {
            name: tool.name,
            description: tool.description,
            parameters: tool.parameters,
        })
        .collect();
    let tool_choice = tool_choice.map(|choice| match choice {
        ToolChoice::Auto => ConversationToolChoice::Auto,
        ToolChoice::None => ConversationToolChoice::None,
        ToolChoice::Required => ConversationToolChoice::Required,
        ToolChoice::Function(name) => ConversationToolChoice::Function(name),
    });

    Ok(ConversationRequest {
        items,
        tools,
        tool_choice,
        model: Some(model.to_string()),
        max_output_tokens,
        temperature,
        length_policy: LengthPolicy::CompletePartial,
        ..ConversationRequest::default()
    })
}

pub(crate) fn map_event(event: SamplingEvent) -> Option<ModelEvent> {
    match event {
        SamplingEvent::StreamStarted { .. } => Some(ModelEvent::Started),
        SamplingEvent::FirstToken { .. } => Some(ModelEvent::FirstToken),
        SamplingEvent::ChannelToken { channel, text, .. } => match channel {
            SamplingChannel::Text | SamplingChannel::Narration => Some(ModelEvent::TextDelta(text)),
            SamplingChannel::Reasoning => Some(ModelEvent::ReasoningDelta(text)),
        },
        SamplingEvent::ReasoningCompleted { signature, .. } => {
            Some(ModelEvent::ReasoningCompleted { signature })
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
        SamplingEvent::Retrying {
            attempt,
            max_retries,
            reason,
            ..
        } => Some(ModelEvent::Retrying {
            attempt,
            max_retries,
            reason,
        }),
        SamplingEvent::Completed { response, .. } => Some(ModelEvent::Completed {
            text: response.assistant_text(),
            tool_calls: response
                .tool_calls()
                .iter()
                .map(|call| ModelToolCall {
                    id: call.id.to_string(),
                    name: call.name.clone(),
                    arguments: call.arguments.to_string(),
                })
                .collect(),
            usage: response.usage.map(map_usage),
            stop_reason: response.stop_reason.map(|reason| format!("{reason:?}")),
        }),
        SamplingEvent::Failed { error, .. } => Some(ModelEvent::Failed {
            message: error.message,
            retryable: error.is_retryable,
            status_code: error.status_code,
        }),
        _ => None,
    }
}

pub(crate) fn map_usage(usage: TokenUsage) -> ModelUsage {
    ModelUsage {
        prompt_tokens: usage.prompt_tokens,
        completion_tokens: usage.completion_tokens,
        total_tokens: usage.total_tokens,
        reasoning_tokens: usage.reasoning_tokens,
        cached_prompt_tokens: usage.cached_prompt_tokens,
    }
}

#[cfg(test)]
#[path = "convert_test.rs"]
mod tests;
