use super::*;
use serde_json::json;

#[test]
fn item_constructors_keep_order_and_content() {
    let call = ModelToolCall {
        id: "call_1".to_string(),
        name: "get_weather".to_string(),
        arguments: "{}".to_string(),
    };
    let items = [
        ModelItem::system("be terse"),
        ModelItem::user("hi"),
        ModelItem::assistant("", vec![call]),
        ModelItem::tool_result("call_1", "sunny"),
    ];
    assert!(matches!(items[0], ModelItem::System { .. }));
    assert!(matches!(items[1], ModelItem::User { .. }));
    assert!(matches!(items[2], ModelItem::Assistant { .. }));
    assert!(matches!(items[3], ModelItem::ToolResult { .. }));
}

#[test]
fn content_parts_support_text_and_images() {
    let parts = [
        ContentPart::Text("hello".to_string()),
        ContentPart::Image(ImageContent {
            media_type: "image/png".to_string(),
            source: ImageSource::Url("https://example.com/a.png".to_string()),
        }),
        ContentPart::Image(ImageContent {
            media_type: "image/jpeg".to_string(),
            source: ImageSource::Base64("Zm9v".to_string()),
        }),
    ];
    assert_eq!(parts.len(), 3);
}

#[test]
fn provider_state_is_opaque_and_tagged() {
    let state = ProviderState::new(
        ModelProtocol::Responses,
        "gpt-test",
        "adapter-1",
        "reasoning_item",
        json!({"id": "rs_1"}),
    );
    assert_eq!(state.schema, 1);
    assert_eq!(state.kind, "reasoning_item");
}

#[test]
fn reasoning_item_round_trips_through_serde() {
    let item = ModelItem::Reasoning {
        text: "think".to_string(),
        signature: Some("sig".to_string()),
        provider_state: None,
    };
    let json = serde_json::to_value(&item).unwrap();
    let back: ModelItem = serde_json::from_value(json).unwrap();
    assert_eq!(item, back);
}

#[test]
fn content_parts_serialize_and_roundtrip_as_typed_json() {
    let parts = vec![
        ContentPart::Text("hello".to_owned()),
        ContentPart::Image(ImageContent {
            media_type: "image/png".to_owned(),
            source: ImageSource::Url("https://example.com/a.png".to_owned()),
        }),
        ContentPart::Image(ImageContent {
            media_type: "image/jpeg".to_owned(),
            source: ImageSource::Base64("Zm9v".to_owned()),
        }),
    ];
    let json = serde_json::to_value(&parts).expect("serialize parts");
    assert_eq!(json[0]["type"], "text");
    assert_eq!(json[0]["content"], "hello");
    assert_eq!(json[1]["type"], "image");
    assert_eq!(json[1]["content"]["media_type"], "image/png");
    assert_eq!(json[1]["content"]["source"]["type"], "url");
    assert_eq!(json[2]["content"]["source"]["type"], "base64");
    let back: Vec<ContentPart> = serde_json::from_value(json).expect("deserialize parts");
    assert_eq!(back, parts);
}
