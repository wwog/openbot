use super::*;
use openbot_model::{ChatMessage, ChatRole, ToolChoice, ToolDefinition};
use serde_json::json;
use xai_grok_sampler::RequestId;
use xai_grok_sampling_types::{ConversationToolChoice, TokenUsage};

fn sample_request() -> ModelRequest {
    ModelRequest {
        system: Some("be terse".to_string()),
        messages: vec![
            ChatMessage::new(ChatRole::User, "hello"),
            ChatMessage::new(ChatRole::Assistant, "hi"),
        ],
        tools: Vec::new(),
        tool_choice: None,
        max_tokens: Some(64),
        temperature: Some(0.2),
    }
}

#[test]
fn request_keeps_system_first_and_message_order() {
    let built = build_request("deepseek-flash", Some(128), Some(0.1), sample_request()).unwrap();
    assert_eq!(built.items.len(), 3);
    assert!(matches!(built.items[0], ConversationItem::System(_)));
    assert!(matches!(built.items[1], ConversationItem::User(_)));
    assert!(matches!(built.items[2], ConversationItem::Assistant(_)));
    assert_eq!(built.model.as_deref(), Some("deepseek-flash"));
    assert_eq!(built.max_output_tokens, Some(64));
    assert_eq!(built.temperature, Some(0.2));
}

#[test]
fn second_system_message_is_rejected() {
    let request = ModelRequest {
        system: Some("first".to_string()),
        messages: vec![ChatMessage::new(ChatRole::System, "second")],
        ..ModelRequest::default()
    };
    assert_eq!(
        build_request("m", None, None, request).unwrap_err(),
        ConvertError::MultipleSystem
    );
}

#[test]
fn tools_and_choice_are_mapped() {
    let request = ModelRequest {
        tools: vec![ToolDefinition {
            name: "get_weather".to_string(),
            description: Some("Get weather by city".to_string()),
            parameters: json!({
                "type": "object",
                "properties": {"city": {"type": "string"}},
                "required": ["city"]
            }),
        }],
        tool_choice: Some(ToolChoice::Function("get_weather".to_string())),
        ..ModelRequest::default()
    };
    let built = build_request("deepseek-flash", None, None, request).unwrap();
    assert_eq!(built.tools.len(), 1);
    assert_eq!(built.tools[0].name, "get_weather");
    assert!(matches!(
        built.tool_choice,
        Some(ConversationToolChoice::Function(name)) if name == "get_weather"
    ));
}

#[test]
fn assistant_tool_call_and_tool_result_round_trip() {
    let tool_call = openbot_model::ModelToolCall {
        id: "call_1".to_string(),
        name: "get_weather".to_string(),
        arguments: r#"{"city":"Paris"}"#.to_string(),
    };
    let request = ModelRequest {
        messages: vec![
            ChatMessage::new(ChatRole::User, "weather?"),
            ChatMessage::assistant_with_tools("", vec![tool_call]),
            ChatMessage::tool_result("call_1", r#"{"temp_c":18}"#),
        ],
        ..ModelRequest::default()
    };
    let built = build_request("deepseek-flash", None, None, request).unwrap();
    assert_eq!(built.items.len(), 3);
    assert!(matches!(built.items[1], ConversationItem::Assistant(_)));
    assert!(matches!(built.items[2], ConversationItem::ToolResult(_)));

    let ConversationItem::Assistant(assistant) = &built.items[1] else {
        panic!("expected assistant");
    };
    assert_eq!(assistant.tool_calls.len(), 1);
    assert_eq!(assistant.tool_calls[0].id.as_ref(), "call_1");

    let ConversationItem::ToolResult(result) = &built.items[2] else {
        panic!("expected tool result");
    };
    assert_eq!(result.tool_call_id, "call_1");
}

#[test]
fn tool_message_without_call_id_is_rejected() {
    let request = ModelRequest {
        messages: vec![ChatMessage {
            role: ChatRole::Tool,
            content: "result".to_string(),
            tool_calls: Vec::new(),
            tool_call_id: None,
        }],
        ..ModelRequest::default()
    };
    assert_eq!(
        build_request("m", None, None, request).unwrap_err(),
        ConvertError::MissingToolCallId
    );
}

#[test]
fn text_and_reasoning_channels_map_to_distinct_events() {
    let text = SamplingEvent::ChannelToken {
        request_id: RequestId::from("r1"),
        channel: SamplingChannel::Text,
        text: "hello".to_string(),
        chunk_index: 1,
    };
    assert_eq!(
        map_event(text),
        Some(ModelEvent::TextDelta("hello".to_string()))
    );

    let reasoning = SamplingEvent::ChannelToken {
        request_id: RequestId::from("r1"),
        channel: SamplingChannel::Reasoning,
        text: "think".to_string(),
        chunk_index: 2,
    };
    assert_eq!(
        map_event(reasoning),
        Some(ModelEvent::ReasoningDelta("think".to_string()))
    );
}

#[test]
fn usage_is_copied_field_by_field() {
    let usage = TokenUsage {
        prompt_tokens: 10,
        completion_tokens: 20,
        total_tokens: 30,
        reasoning_tokens: 5,
        cached_prompt_tokens: 3,
        cache_creation_prompt_tokens: 0,
    };
    let mapped = map_usage(usage);
    assert_eq!(mapped.prompt_tokens, 10);
    assert_eq!(mapped.completion_tokens, 20);
    assert_eq!(mapped.total_tokens, 30);
    assert_eq!(mapped.reasoning_tokens, 5);
    assert_eq!(mapped.cached_prompt_tokens, 3);
}
