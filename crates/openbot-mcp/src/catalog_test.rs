use std::sync::{Arc, Mutex};

use openbot_model::{ContentPart, ImageContent, ImageSource, ToolDefinition};
use openbot_tools::{ToolContext, ToolRegistry};
use serde_json::{Value, json};

use super::*;
use crate::client::{McpClient, McpClientConfig, McpNotification};
use crate::protocol::MCP_PROTOCOL_VERSION;
use crate::test_support::{
    empty_object_schema, fake_transport, initialize_result, result_response, tool, tools_capability,
};

async fn connected(
    tools: Value,
    capabilities: Value,
    mut on_call: impl FnMut(&Value) -> Option<Value> + Send + 'static,
) -> Arc<McpClient> {
    let (transport, mut handle) = fake_transport();
    tokio::spawn(async move {
        while let Some(message) = handle.outgoing.recv().await {
            let method = message.get("method").and_then(Value::as_str).unwrap_or("");
            let reply = match method {
                "initialize" => Some(result_response(
                    &message,
                    initialize_result(MCP_PROTOCOL_VERSION, capabilities.clone()),
                )),
                "tools/list" => Some(result_response(&message, json!({ "tools": tools }))),
                "tools/call" => on_call(&message),
                _ => None,
            };
            if let Some(reply) = reply {
                let _ = handle.incoming.send(reply);
            }
        }
    });
    Arc::new(
        McpClient::connect(transport, McpClientConfig::default())
            .await
            .expect("fake server handshake should succeed"),
    )
}

fn text_result(text: &str) -> Value {
    json!({ "content": [{ "type": "text", "text": text }], "isError": false })
}

fn echo_call(message: &Value) -> Option<Value> {
    Some(result_response(message, text_result("ok")))
}

#[tokio::test]
async fn maps_raw_tool_to_model_visible_definition() {
    let schema = json!({
        "type": "object",
        "properties": { "path": { "type": "string" } },
        "required": ["path"]
    });
    let mut read_file = tool("read_file", "Read a file", schema.clone());
    read_file["annotations"] = json!({ "readOnlyHint": true });

    let client = connected(json!([read_file]), tools_capability(), echo_call).await;
    let catalog = McpToolCatalog::load("filesystem", client).await.unwrap();

    assert_eq!(catalog.issues(), &[]);
    assert_eq!(catalog.entries().len(), 1);
    let entry = &catalog.entries()[0];
    assert_eq!(entry.raw_name, "read_file");
    assert_eq!(entry.callable_name, "mcp__filesystem__read_file");
    assert_eq!(entry.description, "Read a file");
    assert_eq!(entry.input_schema, schema);
    assert_eq!(entry.risk(), RiskLevel::Low);

    let tools = catalog.tools();
    assert_eq!(tools[0].name(), "mcp__filesystem__read_file");
    assert_eq!(
        tools[0].definition(),
        ToolDefinition::Function {
            name: "mcp__filesystem__read_file".to_owned(),
            description: Some("Read a file".to_owned()),
            parameters: schema,
        }
    );

    let mut registry = ToolRegistry::new();
    catalog.register_into(&mut registry).unwrap();
    assert!(registry.contains("mcp__filesystem__read_file"));
}

#[tokio::test]
async fn missing_input_schema_defaults_to_empty_object_and_records_issue() {
    let client = connected(
        json!([{ "name": "ping", "description": "Ping" }]),
        tools_capability(),
        echo_call,
    )
    .await;
    let catalog = McpToolCatalog::load("srv", client).await.unwrap();

    assert_eq!(catalog.entries().len(), 1);
    assert_eq!(
        catalog.entries()[0].input_schema,
        json!({ "type": "object", "properties": {} })
    );
    assert!(
        catalog
            .issues()
            .iter()
            .any(|issue| issue.tool == "ping" && issue.reason.contains("missing inputSchema"))
    );
}

#[tokio::test]
async fn non_object_input_schema_is_skipped_with_issue() {
    let client = connected(
        json!([{ "name": "broken", "inputSchema": ["not", "an", "object"] }]),
        tools_capability(),
        echo_call,
    )
    .await;
    let catalog = McpToolCatalog::load("srv", client).await.unwrap();

    assert!(catalog.entries().is_empty());
    assert!(
        catalog
            .issues()
            .iter()
            .any(|issue| issue.tool == "broken" && issue.reason.contains("not a JSON object"))
    );
}

#[tokio::test]
async fn duplicate_names_after_sanitization_are_skipped() {
    let client = connected(
        json!([
            tool("read.file", "dot", empty_object_schema()),
            tool("read_file", "underscore", empty_object_schema())
        ]),
        tools_capability(),
        echo_call,
    )
    .await;
    let catalog = McpToolCatalog::load("srv", client).await.unwrap();

    assert_eq!(catalog.entries().len(), 1);
    assert_eq!(catalog.entries()[0].raw_name, "read.file");
    assert_eq!(catalog.entries()[0].callable_name, "mcp__srv__read_file");
    assert!(
        catalog
            .issues()
            .iter()
            .any(|issue| issue.tool == "read_file" && issue.reason.contains("duplicate"))
    );
}

#[tokio::test]
async fn annotations_drive_risk_with_destructive_taking_precedence() {
    let mut read_only = tool("read_only", "read", empty_object_schema());
    read_only["annotations"] = json!({ "readOnlyHint": true });
    let mut destructive = tool("destructive", "destroy", empty_object_schema());
    destructive["annotations"] =
        json!({ "readOnlyHint": true, "destructiveHint": true, "idempotentHint": true });
    let plain = tool("plain", "plain", empty_object_schema());

    let client = connected(
        json!([read_only, destructive, plain]),
        tools_capability(),
        echo_call,
    )
    .await;
    let catalog = McpToolCatalog::load("srv", client).await.unwrap();

    assert_eq!(
        catalog.entry("mcp__srv__read_only").unwrap().risk(),
        RiskLevel::Low
    );
    assert_eq!(
        catalog.entry("mcp__srv__destructive").unwrap().risk(),
        RiskLevel::High
    );
    assert_eq!(
        catalog.entry("mcp__srv__plain").unwrap().risk(),
        RiskLevel::Medium
    );
}

#[test]
fn long_model_names_are_truncated_with_a_stable_hash() {
    let server = "a".repeat(80);
    let tool = "b".repeat(80);
    let name = model_tool_name(&server, &tool);

    assert!(name.len() <= MAX_MODEL_TOOL_NAME_BYTES);
    assert!(name.starts_with("mcp__"));
    assert_eq!(name, model_tool_name(&server, &tool));
    assert_ne!(name, model_tool_name(&server, &"c".repeat(80)));
}

#[tokio::test]
async fn execute_uses_raw_name_and_passes_arguments_through() {
    let received = Arc::new(Mutex::new(Vec::<Value>::new()));
    let received_by_server = received.clone();
    let client = connected(
        json!([tool("raw.name", "Raw tool", empty_object_schema())]),
        tools_capability(),
        move |message| {
            received_by_server.lock().unwrap().push(message.clone());
            Some(result_response(message, text_result("done")))
        },
    )
    .await;
    let catalog = McpToolCatalog::load("srv", client).await.unwrap();
    let tool = catalog.tools().into_iter().next().unwrap();

    let output = tool
        .execute(ToolContext::new("."), json!({ "text": "hi" }))
        .await
        .unwrap();
    assert_eq!(output.text_content(), "done");
    assert!(!output.is_error);
    assert!(!output.truncated);

    let received = received.lock().unwrap();
    assert_eq!(received.len(), 1);
    assert_eq!(received[0]["params"]["name"], "raw.name");
    assert_eq!(received[0]["params"]["arguments"], json!({ "text": "hi" }));
}

#[tokio::test]
async fn server_reported_tool_error_stays_model_visible() {
    let client = connected(
        json!([tool("fails", "Fails", empty_object_schema())]),
        tools_capability(),
        |message| {
            Some(result_response(
                message,
                json!({
                    "content": [{ "type": "text", "text": "boom" }],
                    "isError": true
                }),
            ))
        },
    )
    .await;
    let catalog = McpToolCatalog::load("srv", client).await.unwrap();
    let tool = catalog.tools().into_iter().next().unwrap();

    let output = tool
        .execute(ToolContext::new("."), json!({}))
        .await
        .unwrap();
    assert!(output.is_error);
    assert_eq!(output.text_content(), "boom");
}

#[tokio::test]
async fn unsupported_content_blocks_become_explicit_text_markers() {
    let client = connected(
        json!([tool("audio", "Audio", empty_object_schema())]),
        tools_capability(),
        |message| {
            Some(result_response(
                message,
                json!({
                    "content": [
                        { "type": "audio", "data": "AAAA", "mimeType": "audio/wav" },
                        { "type": "resource_link", "name": "spec", "uri": "file:///spec.md" }
                    ]
                }),
            ))
        },
    )
    .await;
    let catalog = McpToolCatalog::load("srv", client).await.unwrap();
    let tool = catalog.tools().into_iter().next().unwrap();

    let output = tool
        .execute(ToolContext::new("."), json!({}))
        .await
        .unwrap();
    let text = output.text_content();
    assert!(text.contains("unsupported content type `audio`"));
    assert!(text.contains("resource_link"));
    assert!(text.contains("file:///spec.md"));
}

#[tokio::test]
async fn image_content_maps_to_model_image_part() {
    let client = connected(
        json!([tool("image", "Image", empty_object_schema())]),
        tools_capability(),
        |message| {
            Some(result_response(
                message,
                json!({
                    "content": [{
                        "type": "image",
                        "data": "aGVsbG8=",
                        "mimeType": "image/png"
                    }]
                }),
            ))
        },
    )
    .await;
    let catalog = McpToolCatalog::load("srv", client).await.unwrap();
    let tool = catalog.tools().into_iter().next().unwrap();

    let output = tool
        .execute(ToolContext::new("."), json!({}))
        .await
        .unwrap();
    assert_eq!(
        output.parts,
        vec![ContentPart::Image(ImageContent {
            media_type: "image/png".to_owned(),
            source: ImageSource::Base64("aGVsbG8=".to_owned()),
        })]
    );
}

#[tokio::test]
async fn output_is_truncated_at_the_configured_budget() {
    let client = connected(
        json!([tool("long", "Long", empty_object_schema())]),
        tools_capability(),
        |message| Some(result_response(message, text_result("0123456789abcdef"))),
    )
    .await;
    let catalog = McpToolCatalog::load("srv", client)
        .await
        .unwrap()
        .with_max_output_bytes(10);
    let tool = catalog.tools().into_iter().next().unwrap();

    let output = tool
        .execute(ToolContext::new("."), json!({}))
        .await
        .unwrap();
    assert!(output.truncated);
    assert_eq!(output.text_content(), "0123456789");
}

#[tokio::test]
async fn zero_output_budget_still_returns_explicit_truncation_marker() {
    let client = connected(
        json!([tool("long", "Long", empty_object_schema())]),
        tools_capability(),
        |message| Some(result_response(message, text_result("0123456789abcdef"))),
    )
    .await;
    let catalog = McpToolCatalog::load("srv", client)
        .await
        .unwrap()
        .with_max_output_bytes(0);
    let tool = catalog.tools().into_iter().next().unwrap();

    let output = tool
        .execute(ToolContext::new("."), json!({}))
        .await
        .unwrap();
    assert!(output.truncated);
    assert!(output.text_content().contains("truncated"));
}

#[tokio::test]
async fn unsupported_capability_fails_catalog_load_instead_of_returning_empty() {
    let client = connected(json!([]), json!({}), echo_call).await;

    let error = McpToolCatalog::load("srv", client).await.unwrap_err();
    assert_eq!(
        error,
        McpError::UnsupportedCapability {
            capability: "tools".to_owned()
        }
    );
}

#[tokio::test]
async fn empty_server_name_is_rejected_before_any_request() {
    let client = connected(json!([]), tools_capability(), echo_call).await;

    let error = McpToolCatalog::load("  ", client).await.unwrap_err();
    assert!(matches!(error, McpError::InvalidArguments { .. }));
}

#[tokio::test]
async fn notifications_are_forwarded_for_catalog_refresh_hooks() {
    let (transport, mut handle) = fake_transport();
    let server = tokio::spawn(async move {
        while let Some(message) = handle.outgoing.recv().await {
            match message.get("method").and_then(Value::as_str).unwrap_or("") {
                "initialize" => {
                    let _ = handle.incoming.send(result_response(
                        &message,
                        initialize_result(MCP_PROTOCOL_VERSION, tools_capability()),
                    ));
                }
                "tools/list" => {
                    let _ = handle.incoming.send(json!({
                        "jsonrpc": "2.0",
                        "method": "notifications/tools/list_changed"
                    }));
                    let _ = handle
                        .incoming
                        .send(result_response(&message, json!({ "tools": [] })));
                }
                _ => {}
            }
        }
    });
    let client = McpClient::connect(transport, McpClientConfig::default())
        .await
        .unwrap();
    let mut notifications = client.subscribe();
    client.list_tools().await.unwrap();

    let notification: McpNotification =
        tokio::time::timeout(std::time::Duration::from_secs(1), notifications.recv())
            .await
            .unwrap()
            .unwrap();
    assert_eq!(notification.method, "notifications/tools/list_changed");

    client.shutdown().await.unwrap();
    server.abort();
}
