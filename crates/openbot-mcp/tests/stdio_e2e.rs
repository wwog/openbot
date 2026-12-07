//! stdio MCP 端到端契约：真实子进程、真实逐行 JSON、真实进程崩溃。
//! fake server 由 crate 的 test bin 提供，路径来自 `CARGO_BIN_EXE`。

use std::sync::Arc;

use openbot_mcp::{McpClient, McpClientConfig, McpServerCommand, McpToolCatalog, StdioTransport};
use openbot_tools::{ToolContext, ToolError, ToolRegistry};
use serde_json::json;

fn command() -> McpServerCommand {
    McpServerCommand::new(env!("CARGO_BIN_EXE_fake_mcp_server"))
}

async fn connect() -> Arc<McpClient> {
    let transport = Arc::new(StdioTransport::spawn(&command()).expect("spawn fake server"));
    Arc::new(
        McpClient::connect(transport, McpClientConfig::default())
            .await
            .expect("initialize fake server"),
    )
}

#[tokio::test]
async fn stdio_handshake_catalog_and_tool_call_round_trip() {
    let client = connect().await;
    assert_eq!(client.server_info().name, "fake-mcp");
    assert_eq!(
        client.server().instructions.as_deref(),
        Some("fake stdio server")
    );

    let catalog = McpToolCatalog::load("fake", client.clone()).await.unwrap();
    assert!(catalog.issues().is_empty());
    let names: Vec<_> = catalog
        .entries()
        .iter()
        .map(|entry| entry.callable_name.as_str())
        .collect();
    assert_eq!(names, ["mcp__fake__crash", "mcp__fake__echo"]);

    let echo = catalog.entry("mcp__fake__echo").unwrap();
    assert_eq!(echo.raw_name, "echo");
    assert_eq!(echo.input_schema["required"], json!(["text"]));

    let mut registry = ToolRegistry::new();
    catalog.register_into(&mut registry).unwrap();
    let output = registry
        .execute(
            "mcp__fake__echo",
            ToolContext::new("."),
            json!({ "text": "hello" }),
        )
        .await
        .unwrap();
    assert_eq!(output.text_content(), "echo: hello");
    assert!(!output.is_error);
    assert!(!output.truncated);

    client.shutdown().await.unwrap();
    assert!(client.is_closed());
}

#[tokio::test]
async fn child_process_exit_degrades_to_unavailable_not_hang() {
    let client = connect().await;
    let catalog = McpToolCatalog::load("fake", client.clone()).await.unwrap();
    let crash = catalog
        .tools()
        .into_iter()
        .find(|tool| tool.name() == "mcp__fake__crash")
        .expect("crash tool must be in catalog");

    let error = crash
        .execute(ToolContext::new("."), json!({}))
        .await
        .expect_err("crashed server must not produce a tool result");
    assert!(
        matches!(&error, ToolError::Unavailable(message) if message.contains("closed")),
        "unexpected error: {error:?}"
    );
    assert!(client.is_closed());
}
