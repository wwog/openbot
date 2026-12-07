use serde_json::json;

use super::*;

#[test]
fn initialize_request_matches_mcp_wire_golden() {
    let params = InitializeParams {
        protocol_version: MCP_PROTOCOL_VERSION.to_owned(),
        capabilities: ClientCapabilities {},
        client_info: Implementation {
            name: "openbot".to_owned(),
            version: "0.1.0".to_owned(),
        },
    };
    let message = request_message(1, "initialize", serde_json::to_value(params).unwrap());

    assert_eq!(
        message,
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": { "name": "openbot", "version": "0.1.0" }
            }
        })
    );
}

#[test]
fn initialize_result_parses_camel_case_capabilities_and_unknown_entries() {
    let result: InitializeResult = serde_json::from_value(json!({
        "protocolVersion": "2025-06-18",
        "capabilities": {
            "tools": { "listChanged": true },
            "logging": {},
            "customCapability": { "enabled": true }
        },
        "serverInfo": { "name": "fake", "version": "1.2.3" },
        "instructions": "read the docs first"
    }))
    .unwrap();

    assert_eq!(result.protocol_version, "2025-06-18");
    assert!(result.supports_tools());
    assert!(result.capabilities.tools.unwrap().list_changed);
    assert!(result.capabilities.extra.contains_key("customCapability"));
    assert_eq!(result.server_info.name, "fake");
    assert_eq!(result.instructions.as_deref(), Some("read the docs first"));
}

#[test]
fn initialize_result_without_tools_capability_is_detectable() {
    let result: InitializeResult = serde_json::from_value(json!({
        "protocolVersion": "2025-03-26",
        "capabilities": {},
        "serverInfo": { "name": "fake", "version": "0.0.1" }
    }))
    .unwrap();

    assert!(!result.supports_tools());
}

#[test]
fn list_tools_result_parses_schema_and_cursor() {
    let result: ListToolsResult = serde_json::from_value(json!({
        "tools": [{
            "name": "read_file",
            "description": "Read a file",
            "inputSchema": {
                "type": "object",
                "properties": { "path": { "type": "string" } },
                "required": ["path"]
            },
            "annotations": { "readOnlyHint": true }
        }],
        "nextCursor": "page-2"
    }))
    .unwrap();

    assert_eq!(result.tools.len(), 1);
    assert_eq!(result.tools[0].name, "read_file");
    assert_eq!(
        result.tools[0].input_schema.as_ref().unwrap()["type"],
        "object"
    );
    assert_eq!(result.next_cursor.as_deref(), Some("page-2"));
}

#[test]
fn call_tool_result_maps_text_image_and_unsupported_blocks() {
    let result = McpCallToolResult::from_value(json!({
        "content": [
            { "type": "text", "text": "hello" },
            { "type": "image", "data": "aGVsbG8=", "mimeType": "image/png" },
            { "type": "audio", "data": "AAAA", "mimeType": "audio/wav" },
            { "type": "resource_link", "name": "spec", "uri": "file:///spec.md" },
            { "type": "not_real" }
        ],
        "isError": true
    }))
    .unwrap();

    assert!(result.is_error);
    assert_eq!(
        result.content,
        vec![
            McpContent::Text("hello".to_owned()),
            McpContent::Image {
                media_type: "image/png".to_owned(),
                data: "aGVsbG8=".to_owned(),
            },
            McpContent::Unsupported {
                kind: "audio".to_owned(),
                summary: None,
            },
            McpContent::Unsupported {
                kind: "resource_link".to_owned(),
                summary: Some("spec (file:///spec.md)".to_owned()),
            },
            McpContent::Unsupported {
                kind: "not_real".to_owned(),
                summary: None,
            },
        ]
    );
}

#[test]
fn malformed_content_block_is_marked_not_fatal() {
    let result = McpCallToolResult::from_value(json!({
        "content": [
            { "type": "text" },
            { "type": "image", "data": "x" }
        ]
    }))
    .unwrap();

    assert_eq!(result.content.len(), 2);
    assert!(matches!(
        &result.content[0],
        McpContent::Unsupported { kind, summary }
            if kind == "text" && summary.as_deref() == Some("missing `text` field")
    ));
    assert!(matches!(
        &result.content[1],
        McpContent::Unsupported { kind, .. } if kind == "image"
    ));
}

#[test]
fn call_tool_result_rejects_non_object_result() {
    let error = McpCallToolResult::from_value(json!("not an object")).unwrap_err();
    assert!(error.contains("invalid type"));
}

#[test]
fn request_id_accepts_stringified_numbers_for_gateway_compat() {
    assert_eq!(RequestId::Number(7).as_u64(), Some(7));
    assert_eq!(RequestId::String("7".to_owned()).as_u64(), Some(7));
    assert_eq!(RequestId::String("seven".to_owned()).as_u64(), None);
}

#[test]
fn notification_and_error_response_omit_forbidden_fields() {
    let notification = notification_message("notifications/initialized", Value::Null);
    assert_eq!(
        notification,
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })
    );

    let error = error_response(&RequestId::Number(9), METHOD_NOT_FOUND, "not implemented");
    assert_eq!(
        error,
        json!({
            "jsonrpc": "2.0",
            "id": 9,
            "error": { "code": -32601, "message": "not implemented" }
        })
    );
}

#[test]
fn incoming_message_classification_distinguishes_responses_requests_notifications() {
    let response: IncomingMessage =
        serde_json::from_value(json!({ "jsonrpc": "2.0", "id": 1, "result": {} })).unwrap();
    assert!(response.is_response());
    assert!(!response.is_server_request());

    let request: IncomingMessage = serde_json::from_value(json!({
        "jsonrpc": "2.0", "id": 2, "method": "sampling/createMessage", "params": {}
    }))
    .unwrap();
    assert!(request.is_server_request());
    assert!(!request.is_response());

    let notification: IncomingMessage = serde_json::from_value(json!({
        "jsonrpc": "2.0", "method": "notifications/tools/list_changed"
    }))
    .unwrap();
    assert!(!notification.is_response());
    assert!(!notification.is_server_request());
}
