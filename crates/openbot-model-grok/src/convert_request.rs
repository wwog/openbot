//! ModelRequest → grok ConversationRequest。
//! 只做结构映射；网络、重试、取消由 client/上层负责。
//! 未知或不可表达的字段显式报错，不静默丢弃。

use std::sync::Arc;

use openbot_model::{
    ContentPart as ModelContentPart, DiagnosticKind, HostedTool as ModelHostedTool,
    LengthPolicy as ModelLengthPolicy, ModelCapabilities, ModelEvent, ModelItem, ModelProtocol,
    ModelRequest, ModelToolCall, ProviderState, ReasoningEffort, ToolChoice as ModelToolChoice,
    ToolDefinition,
};
use xai_grok_sampling_types::{
    AssistantItem, BackendToolCallItem, ContentPart as GrokContentPart, ConversationItem,
    ConversationRequest, ConversationToolChoice, HostedTool as GrokHostedTool,
    LengthPolicy as GrokLengthPolicy, ReasoningEffort as GrokReasoningEffort, SyntheticReason,
    SystemItem, ToolCall as GrokToolCall, ToolResultItem, ToolSpec as GrokToolSpec, UserItem,
};

/// 请求映射错误。
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ConvertError {
    #[error("stop sequences are not supported by this adapter")]
    StopSequences,
    #[error("hosted tool filters are not supported yet")]
    HostedToolFilters,
    #[error("hosted tool is not supported by grok-build conversation API")]
    UnsupportedHostedTool,
    #[error("invalid backend tool provider state")]
    InvalidBackendToolState,
}

pub(crate) fn build_request(
    model: &str,
    protocol: ModelProtocol,
    max_tokens: Option<u32>,
    temperature: Option<f32>,
    request: ModelRequest,
) -> Result<ConversationRequest, ConvertError> {
    if !request.params.stop.is_empty() {
        return Err(ConvertError::StopSequences);
    }

    let mut items = Vec::with_capacity(request.items.len());
    for item in request.items {
        items.push(map_item(item, protocol, model)?);
    }

    let tools = request
        .tools
        .into_iter()
        .flat_map(map_tool_definition)
        .collect();
    let hosted_tools = request
        .hosted_tools
        .into_iter()
        .map(map_hosted_tool)
        .collect::<Result<Vec<_>, _>>()?;

    Ok(ConversationRequest {
        items,
        tools,
        hosted_tools,
        tool_choice: request.tool_choice.map(map_tool_choice),
        model: Some(model.to_string()),
        temperature: request.params.temperature.or(temperature),
        max_output_tokens: request.params.max_tokens.or(max_tokens),
        top_p: request.params.top_p,
        reasoning_effort: request.params.reasoning_effort.map(map_reasoning_effort),
        json_schema: request.response_format.map(|format| match format {
            openbot_model::ResponseFormat::JsonSchema { schema, .. } => schema,
        }),
        prompt_cache_key: request.cache.prompt_cache_key,
        length_policy: map_length_policy(request.length_policy),
        ..ConversationRequest::default()
    })
}

/// 请求里被 adapter 降级的部分；发送前作为 `Diagnostic::Degraded` 交给调用方。
///
/// 只报告「形状被改写」的工具：Freeform 变成 JSON function，Namespace 被拍平。
/// 真正的拒绝仍走 `build_request` 的错误，不在这里假装成功。
pub(crate) fn degraded_diagnostics(
    request: &ModelRequest,
    capabilities: &ModelCapabilities,
) -> Vec<ModelEvent> {
    let mut diagnostics = Vec::new();
    for tool in &request.tools {
        collect_tool_degradations(tool, "", capabilities, &mut diagnostics);
    }
    diagnostics
}

fn collect_tool_degradations(
    tool: &ToolDefinition,
    prefix: &str,
    capabilities: &ModelCapabilities,
    diagnostics: &mut Vec<ModelEvent>,
) {
    match tool {
        ToolDefinition::Function { .. } => {}
        ToolDefinition::Freeform { name, .. } => {
            if !capabilities.freeform_tools {
                diagnostics.push(ModelEvent::Diagnostic {
                    kind: DiagnosticKind::Degraded,
                    payload: serde_json::json!({
                        "feature": "freeform_tools",
                        "tool": qualify(prefix, name),
                        "action": "mapped_to_function_schema",
                    }),
                });
            }
        }
        ToolDefinition::Namespace { name, tools, .. } => {
            let visible_name = qualify(prefix, name);
            if !capabilities.tool_namespaces {
                diagnostics.push(ModelEvent::Diagnostic {
                    kind: DiagnosticKind::Degraded,
                    payload: serde_json::json!({
                        "feature": "tool_namespaces",
                        "tool": visible_name,
                        "action": "flattened_to_function_names",
                        "separator": "__",
                    }),
                });
            }
            for nested in tools {
                collect_tool_degradations(nested, &visible_name, capabilities, diagnostics);
            }
        }
    }
}

fn qualify(prefix: &str, name: &str) -> String {
    if prefix.is_empty() {
        name.to_string()
    } else {
        format!("{prefix}__{name}")
    }
}

fn map_item(
    item: ModelItem,
    protocol: ModelProtocol,
    model: &str,
) -> Result<ConversationItem, ConvertError> {
    Ok(match item {
        ModelItem::System { text } => ConversationItem::System(SystemItem {
            content: Arc::from(text),
            synthetic_reason: SyntheticReason::primary(),
        }),
        ModelItem::User { parts } => ConversationItem::User(UserItem {
            content: map_parts(parts),
            ..UserItem::default()
        }),
        ModelItem::Assistant {
            content,
            tool_calls,
            ..
        } => ConversationItem::Assistant(AssistantItem {
            content: Arc::from(content),
            tool_calls: tool_calls.into_iter().map(map_tool_call).collect(),
            model_id: None,
            model_fingerprint: None,
            reasoning_effort: None,
        }),
        ModelItem::ToolResult {
            tool_call_id,
            parts,
            is_error: _,
        } => {
            let (content, images) = split_tool_result_parts(parts);
            ConversationItem::ToolResult(ToolResultItem {
                tool_call_id,
                content: Arc::from(content),
                images,
            })
        }
        ModelItem::Reasoning {
            text,
            signature,
            provider_state,
        } => ConversationItem::Reasoning(reasoning_item(
            text,
            signature,
            provider_state,
            protocol,
            model,
        )),
        ModelItem::BackendToolCall { provider_state } => {
            if provider_state.protocol != protocol || provider_state.model != model {
                return Err(ConvertError::InvalidBackendToolState);
            }
            let backend: BackendToolCallItem = serde_json::from_value(provider_state.payload)
                .map_err(|_| ConvertError::InvalidBackendToolState)?;
            ConversationItem::BackendToolCall(backend)
        }
    })
}

fn map_parts(parts: Vec<ModelContentPart>) -> Vec<GrokContentPart> {
    parts.into_iter().map(map_part).collect()
}

fn map_part(part: ModelContentPart) -> GrokContentPart {
    match part {
        ModelContentPart::Text(text) => GrokContentPart::Text {
            text: Arc::from(text),
        },
        ModelContentPart::Image { media_type, source } => GrokContentPart::Image {
            url: Arc::from(image_url(&media_type, source)),
        },
    }
}

fn split_tool_result_parts(parts: Vec<ModelContentPart>) -> (String, Vec<GrokContentPart>) {
    let mut text = Vec::new();
    let mut images = Vec::new();
    for part in parts {
        match part {
            ModelContentPart::Text(value) => text.push(value),
            image @ ModelContentPart::Image { .. } => images.push(map_part(image)),
        }
    }
    (text.join("\n"), images)
}

fn image_url(media_type: &str, source: openbot_model::ImageSource) -> String {
    match source {
        openbot_model::ImageSource::Url(url) => url,
        openbot_model::ImageSource::Base64(data) => {
            format!("data:{media_type};base64,{data}")
        }
    }
}

fn reasoning_item(
    text: String,
    signature: Option<String>,
    provider_state: Option<ProviderState>,
    protocol: ModelProtocol,
    model: &str,
) -> xai_grok_sampling_types::rs::ReasoningItem {
    if let Some(state) = provider_state
        && state.protocol == protocol
        && state.model == model
        && state.kind == "reasoning_item"
        && let Ok(item) = serde_json::from_value(state.payload)
    {
        return item;
    }

    xai_grok_sampling_types::rs::ReasoningItem {
        id: String::new(),
        summary: if text.is_empty() {
            Vec::new()
        } else {
            vec![xai_grok_sampling_types::rs::SummaryPart::SummaryText(
                xai_grok_sampling_types::rs::SummaryTextContent { text },
            )]
        },
        content: None,
        encrypted_content: signature,
        status: None,
    }
}

fn map_tool_call(call: ModelToolCall) -> GrokToolCall {
    GrokToolCall {
        id: Arc::from(call.id),
        name: call.name,
        arguments: Arc::from(call.arguments),
    }
}

fn map_tool_definition(tool: ToolDefinition) -> Vec<GrokToolSpec> {
    match tool {
        ToolDefinition::Function {
            name,
            description,
            parameters,
        } => vec![GrokToolSpec {
            name,
            description,
            parameters,
        }],
        ToolDefinition::Freeform {
            name,
            description,
            format,
        } => vec![GrokToolSpec {
            name,
            description: Some(format!(
                "{}\n\nFreeform tool (format: {format}); input is the raw tool payload.",
                description.unwrap_or_default()
            )),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {"input": {"type": "string"}},
                "required": ["input"]
            }),
        }],
        ToolDefinition::Namespace {
            name,
            description: _,
            tools,
        } => tools
            .into_iter()
            .flat_map(|nested| prefix_tool(name.as_str(), nested))
            .collect(),
    }
}

fn prefix_tool(prefix: &str, tool: ToolDefinition) -> Vec<GrokToolSpec> {
    match tool {
        ToolDefinition::Function {
            name,
            description,
            parameters,
        } => vec![GrokToolSpec {
            name: format!("{prefix}__{name}"),
            description,
            parameters,
        }],
        ToolDefinition::Freeform {
            name,
            description,
            format,
        } => map_tool_definition(ToolDefinition::Freeform {
            name: format!("{prefix}__{name}"),
            description,
            format,
        }),
        ToolDefinition::Namespace {
            name,
            description: _,
            tools,
        } => tools
            .into_iter()
            .flat_map(|nested| prefix_tool(&format!("{prefix}__{name}"), nested))
            .collect(),
    }
}

fn map_hosted_tool(tool: ModelHostedTool) -> Result<GrokHostedTool, ConvertError> {
    match tool {
        ModelHostedTool::WebSearch { filters } => {
            if filters.is_some() {
                return Err(ConvertError::HostedToolFilters);
            }
            Ok(GrokHostedTool::WebSearch { options: None })
        }
        ModelHostedTool::XSearch => Ok(GrokHostedTool::XSearch { options: None }),
        ModelHostedTool::CodeInterpreter | ModelHostedTool::ToolSearch => {
            Err(ConvertError::UnsupportedHostedTool)
        }
    }
}

fn map_tool_choice(choice: ModelToolChoice) -> ConversationToolChoice {
    match choice {
        ModelToolChoice::Auto => ConversationToolChoice::Auto,
        ModelToolChoice::None => ConversationToolChoice::None,
        ModelToolChoice::Required => ConversationToolChoice::Required,
        ModelToolChoice::Function { name } => ConversationToolChoice::Function(name),
    }
}

fn map_reasoning_effort(effort: ReasoningEffort) -> GrokReasoningEffort {
    match effort {
        ReasoningEffort::Minimal => GrokReasoningEffort::Minimal,
        ReasoningEffort::Low => GrokReasoningEffort::Low,
        ReasoningEffort::Medium => GrokReasoningEffort::Medium,
        ReasoningEffort::High => GrokReasoningEffort::High,
    }
}

fn map_length_policy(policy: ModelLengthPolicy) -> GrokLengthPolicy {
    match policy {
        ModelLengthPolicy::Fail => GrokLengthPolicy::Fail,
        ModelLengthPolicy::CompleteToolCalls => GrokLengthPolicy::CompleteToolCalls,
        ModelLengthPolicy::CompletePartial => GrokLengthPolicy::CompletePartial,
    }
}

#[cfg(test)]
#[path = "convert_request_test.rs"]
mod tests;
