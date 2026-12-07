use std::sync::Arc;

use super::*;
use openbot_model::{ModelMetrics, ProviderState};
use xai_grok_sampling_types::{
    AssistantItem, ConversationItem, ConversationResponse, TokenUsage, synthesized_reasoning_item,
};

fn base_response() -> ConversationResponse {
    ConversationResponse {
        items: vec![ConversationItem::Assistant(AssistantItem {
            content: Arc::from("hello"),
            tool_calls: vec![],
            model_id: None,
            model_fingerprint: None,
            reasoning_effort: None,
        })],
        stop_reason: Some(GrokStopReason::Stop),
        usage: Some(TokenUsage {
            prompt_tokens: 10,
            completion_tokens: 2,
            total_tokens: 12,
            reasoning_tokens: 0,
            cached_prompt_tokens: 3,
            cache_creation_prompt_tokens: 4,
        }),
        cost_usd_ticks: Some(7),
        message_chunks_emitted: 1,
        doom_loop_signals: vec![],
        stop_message: Some("done".to_string()),
        message_id: Some("msg_1".to_string()),
        raw_stop_reason: Some("stop".to_string()),
        stop_sequence: None,
    }
}

#[test]
fn response_keeps_text_usage_and_stop_details() {
    let mapped = map_response(
        openbot_model::ModelProtocol::ChatCompletions,
        "m",
        &base_response(),
        ModelMetrics::default(),
    );
    assert_eq!(mapped.assistant_text(), "hello");
    assert_eq!(mapped.stop, openbot_model::StopReason::EndTurn);
    assert_eq!(mapped.stop_message.as_deref(), Some("done"));
    assert_eq!(mapped.message_id.as_deref(), Some("msg_1"));
    assert_eq!(mapped.cost_usd_ticks, Some(7));
    let usage = mapped.usage.unwrap();
    assert_eq!(usage.cached_prompt_tokens, 3);
    assert_eq!(usage.cache_creation_prompt_tokens, 4);
}

#[test]
fn reasoning_item_keeps_signature_and_opaque_state() {
    let mut reasoning = synthesized_reasoning_item("think");
    reasoning.encrypted_content = Some("sig".to_string());
    let mut response = base_response();
    response
        .items
        .insert(0, ConversationItem::Reasoning(reasoning));
    let mapped = map_response(
        openbot_model::ModelProtocol::Messages,
        "m",
        &response,
        ModelMetrics::default(),
    );
    let ModelItem::Reasoning {
        text,
        signature,
        provider_state,
    } = &mapped.items[0]
    else {
        panic!("expected reasoning");
    };
    assert_eq!(text, "think");
    assert_eq!(signature.as_deref(), Some("sig"));
    assert!(provider_state.is_some());
}

#[test]
fn tool_use_stop_maps_to_tool_use() {
    let mut response = base_response();
    response.stop_reason = Some(GrokStopReason::ToolCalls);
    let mapped = map_response(
        openbot_model::ModelProtocol::ChatCompletions,
        "m",
        &response,
        ModelMetrics::default(),
    );
    assert_eq!(mapped.stop, openbot_model::StopReason::ToolUse);
}

#[test]
fn provider_state_is_not_fabricated_for_plain_text() {
    let mapped = map_response(
        openbot_model::ModelProtocol::ChatCompletions,
        "m",
        &base_response(),
        ModelMetrics::default(),
    );
    assert!(mapped.provider_state.is_none());
    assert!(matches!(
        mapped.items[0],
        ModelItem::Assistant {
            provider_state: None,
            ..
        }
    ));
}

#[allow(dead_code)]
fn _provider_state_type(_: ProviderState) {}
