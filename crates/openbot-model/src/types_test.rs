use super::*;

#[test]
fn protocol_names_are_stable() {
    assert_eq!(ModelProtocol::ChatCompletions.as_str(), "chat_completions");
    assert_eq!(ModelProtocol::Responses.as_str(), "responses");
    assert_eq!(ModelProtocol::Messages.as_str(), "messages");
}

#[test]
fn config_debug_redacts_api_key() {
    let config = ModelConfig::new(
        ModelProtocol::Messages,
        "https://api.deepseek.com/anthropic",
        "sk-secret-value",
        "deepseek-flash",
    );
    let debug = format!("{config:?}");
    assert!(debug.contains("<redacted>"));
    assert!(!debug.contains("sk-secret-value"));
}

#[test]
fn chat_message_keeps_role_and_content() {
    let message = ChatMessage::new(ChatRole::User, "hello");
    assert_eq!(message.role, ChatRole::User);
    assert_eq!(message.content, "hello");
    assert!(message.tool_calls.is_empty());
    assert_eq!(message.tool_call_id, None);
}

#[test]
fn tool_helpers_set_the_link_fields() {
    let call = ModelToolCall {
        id: "call_1".to_string(),
        name: "get_weather".to_string(),
        arguments: "{}".to_string(),
    };
    let assistant = ChatMessage::assistant_with_tools("", vec![call]);
    assert_eq!(assistant.role, ChatRole::Assistant);
    assert_eq!(assistant.tool_calls.len(), 1);

    let result = ChatMessage::tool_result("call_1", "sunny");
    assert_eq!(result.role, ChatRole::Tool);
    assert_eq!(result.tool_call_id.as_deref(), Some("call_1"));
}

#[test]
fn usage_defaults_to_zero() {
    let usage = ModelUsage::default();
    assert_eq!(usage.total_tokens, 0);
    assert_eq!(usage.cached_prompt_tokens, 0);
}
