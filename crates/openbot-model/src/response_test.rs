use super::*;
use crate::conversation::ModelToolCall;

#[test]
fn assistant_text_concatenates_assistant_items() {
    let response = ModelResponse {
        items: vec![
            ModelItem::Reasoning {
                text: "think".to_string(),
                signature: None,
                provider_state: None,
            },
            ModelItem::assistant("hello ", vec![]),
            ModelItem::assistant("world", vec![]),
        ],
        stop: StopReason::EndTurn,
        stop_message: None,
        raw_stop_reason: Some("stop".to_string()),
        stop_sequence: None,
        message_id: None,
        usage: None,
        cost_usd_ticks: None,
        metrics: ModelMetrics::default(),
        provider_state: None,
    };
    assert_eq!(response.assistant_text(), "hello world");
}

#[test]
fn tool_calls_are_read_from_assistant_items() {
    let call = ModelToolCall {
        id: "call_1".to_string(),
        name: "shell".to_string(),
        arguments: "{}".to_string(),
    };
    let response = ModelResponse {
        items: vec![ModelItem::assistant("", vec![call])],
        stop: StopReason::ToolUse,
        stop_message: None,
        raw_stop_reason: None,
        stop_sequence: None,
        message_id: None,
        usage: Some(ModelUsage::default()),
        cost_usd_ticks: None,
        metrics: ModelMetrics::default(),
        provider_state: None,
    };
    assert_eq!(response.tool_calls().len(), 1);
    assert_eq!(response.tool_calls()[0].name, "shell");
}
