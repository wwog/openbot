use super::*;
use openbot_model::{ContentPart, ImageSource, ModelItem, ModelRequest, ToolDefinition};
use serde_json::json;
use xai_grok_sampling_types::{reasoning_item_text, synthesized_reasoning_item};

#[test]
fn multiple_system_messages_are_kept() {
    let request = ModelRequest {
        items: vec![
            ModelItem::system("first"),
            ModelItem::system("second"),
            ModelItem::user("hi"),
        ],
        ..ModelRequest::default()
    };
    let built = build_request("m", ModelProtocol::ChatCompletions, None, None, request).unwrap();
    assert_eq!(built.items.len(), 3);
    assert!(matches!(built.items[0], ConversationItem::System(_)));
    assert!(matches!(built.items[1], ConversationItem::System(_)));
    assert!(matches!(built.items[2], ConversationItem::User(_)));
}

#[test]
fn reasoning_signature_maps_to_thinking_block() {
    let request = ModelRequest {
        items: vec![ModelItem::Reasoning {
            text: "think".to_string(),
            signature: Some("sig".to_string()),
            provider_state: None,
        }],
        ..ModelRequest::default()
    };
    let built = build_request("m", ModelProtocol::Messages, None, None, request).unwrap();
    let ConversationItem::Reasoning(reasoning) = &built.items[0] else {
        panic!("expected reasoning");
    };
    assert_eq!(reasoning.encrypted_content.as_deref(), Some("sig"));
    assert_eq!(reasoning_item_text(reasoning), "think");
}

#[test]
fn reasoning_provider_state_round_trips_without_loss() {
    let mut original = synthesized_reasoning_item("think");
    original.encrypted_content = Some("sig".to_string());
    let payload = serde_json::to_value(&original).unwrap();
    let state = ProviderState::new(
        ModelProtocol::Messages,
        "m",
        "openbot-model-grok/0.1",
        "reasoning_item",
        payload,
    );
    let request = ModelRequest {
        items: vec![ModelItem::Reasoning {
            text: String::new(),
            signature: None,
            provider_state: Some(state),
        }],
        ..ModelRequest::default()
    };
    let built = build_request("m", ModelProtocol::Messages, None, None, request).unwrap();
    let ConversationItem::Reasoning(reasoning) = &built.items[0] else {
        panic!("expected reasoning");
    };
    assert_eq!(reasoning.encrypted_content.as_deref(), Some("sig"));
    assert_eq!(reasoning_item_text(reasoning), "think");
}

#[test]
fn user_image_maps_to_provider_image_part() {
    let request = ModelRequest {
        items: vec![ModelItem::User {
            parts: vec![
                ContentPart::Text("describe".to_string()),
                ContentPart::Image {
                    media_type: "image/png".to_string(),
                    source: ImageSource::Base64("Zm9v".to_string()),
                },
            ],
        }],
        ..ModelRequest::default()
    };
    let built = build_request("m", ModelProtocol::Messages, None, None, request).unwrap();
    let ConversationItem::User(user) = &built.items[0] else {
        panic!("expected user");
    };
    assert_eq!(user.content.len(), 2);
    assert!(matches!(
        user.content[1],
        xai_grok_sampling_types::ContentPart::Image { .. }
    ));
}

#[test]
fn hosted_web_search_maps_for_responses() {
    let request = ModelRequest {
        hosted_tools: vec![openbot_model::HostedTool::WebSearch { filters: None }],
        ..ModelRequest::default()
    };
    let built = build_request("m", ModelProtocol::Responses, None, None, request).unwrap();
    assert_eq!(built.hosted_tools.len(), 1);
}

#[test]
fn tool_result_keeps_text_and_image() {
    let request = ModelRequest {
        items: vec![ModelItem::ToolResult {
            tool_call_id: "call_1".to_string(),
            parts: vec![
                ContentPart::Text("sunny".to_string()),
                ContentPart::Image {
                    media_type: "image/png".to_string(),
                    source: ImageSource::Url("https://example.com/a.png".to_string()),
                },
            ],
            is_error: false,
        }],
        ..ModelRequest::default()
    };
    let built = build_request("m", ModelProtocol::Messages, None, None, request).unwrap();
    let ConversationItem::ToolResult(result) = &built.items[0] else {
        panic!("expected tool result");
    };
    assert_eq!(result.content.as_ref(), "sunny");
    assert_eq!(result.images.len(), 1);
}

#[test]
fn namespace_tools_are_flattened_stably() {
    let request = ModelRequest {
        tools: vec![ToolDefinition::Namespace {
            name: "mcp".to_string(),
            description: None,
            tools: vec![ToolDefinition::Function {
                name: "search".to_string(),
                description: None,
                parameters: json!({"type": "object"}),
            }],
        }],
        ..ModelRequest::default()
    };
    let built = build_request("m", ModelProtocol::ChatCompletions, None, None, request).unwrap();
    assert_eq!(built.tools.len(), 1);
    assert_eq!(built.tools[0].name, "mcp__search");
}

#[test]
fn stop_sequences_are_explicitly_rejected() {
    let request = ModelRequest {
        params: openbot_model::SamplingParams {
            stop: vec!["END".to_string()],
            ..Default::default()
        },
        ..ModelRequest::default()
    };
    assert_eq!(
        build_request("m", ModelProtocol::ChatCompletions, None, None, request).unwrap_err(),
        ConvertError::StopSequences
    );
}
