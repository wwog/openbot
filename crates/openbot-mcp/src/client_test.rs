use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::task::JoinHandle;

use super::*;
use crate::test_support::{
    FakeHandle, FakeTransport, empty_object_schema, error_response, fake_transport,
    initialize_result, notification, result_response, tool, tools_capability,
};

fn spawn_scripted_server(
    mut handle: FakeHandle,
    mut respond: impl FnMut(&Value) -> Option<Value> + Send + 'static,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        while let Some(message) = handle.outgoing.recv().await {
            if let Some(reply) = respond(&message) {
                let _ = handle.incoming.send(reply);
            }
        }
    })
}

async fn connect_with(
    respond: impl FnMut(&Value) -> Option<Value> + Send + 'static,
) -> (McpClient, FakeTransport, JoinHandle<()>) {
    connect_with_config(McpClientConfig::default(), respond).await
}

async fn connect_with_config(
    config: McpClientConfig,
    respond: impl FnMut(&Value) -> Option<Value> + Send + 'static,
) -> (McpClient, FakeTransport, JoinHandle<()>) {
    let (transport, handle) = fake_transport();
    let server = spawn_scripted_server(handle, respond);
    let client = McpClient::connect(transport.clone(), config)
        .await
        .expect("handshake should succeed");
    (client, transport, server)
}

fn method(message: &Value) -> &str {
    message.get("method").and_then(Value::as_str).unwrap_or("")
}

fn default_respond(message: &Value) -> Option<Value> {
    match method(message) {
        "initialize" => Some(result_response(
            message,
            initialize_result(&MCP_PROTOCOL_VERSION.to_string(), tools_capability()),
        )),
        "tools/list" => Some(result_response(
            message,
            json!({ "tools": [tool("echo", "Echo text", empty_object_schema())] }),
        )),
        "tools/call" => Some(result_response(
            message,
            json!({ "content": [{ "type": "text", "text": "ok" }], "isError": false }),
        )),
        _ => None,
    }
}

fn text_result(text: &str) -> Value {
    json!({ "content": [{ "type": "text", "text": text }], "isError": false })
}

async fn wait_until(mut predicate: impl FnMut() -> bool) {
    tokio::time::timeout(Duration::from_secs(2), async {
        while !predicate() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("condition was not met before timeout");
}

#[tokio::test]
async fn handshake_and_list_tools_follow_mcp_wire_contract() {
    let (client, transport, server) = connect_with(default_respond).await;

    assert_eq!(client.server_info().name, "fake");
    assert_eq!(
        client.server().instructions.as_deref(),
        Some("fake instructions")
    );
    assert!(client.server().capabilities.tools.is_some());

    let tools = client.list_tools().await.unwrap();
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0].name, "echo");

    let sent = transport.sent();
    let initialize = sent
        .iter()
        .find(|message| method(message) == "initialize")
        .expect("initialize request must be sent");
    assert_eq!(
        initialize["params"]["protocolVersion"],
        MCP_PROTOCOL_VERSION.to_string()
    );
    assert_eq!(initialize["params"]["clientInfo"]["name"], "openbot");
    assert_eq!(initialize["params"]["capabilities"], json!({}));

    assert!(
        sent.iter()
            .any(|message| method(message) == "notifications/initialized"),
        "client must acknowledge initialization"
    );

    server.abort();
}

#[tokio::test]
async fn list_tools_paginates_until_cursor_is_exhausted() {
    let (client, transport, server) = connect_with(|message| match method(message) {
        "initialize" => Some(result_response(
            message,
            initialize_result(&MCP_PROTOCOL_VERSION.to_string(), tools_capability()),
        )),
        "tools/list" => {
            let cursor = message["params"].get("cursor").and_then(Value::as_str);
            match cursor {
                None => Some(result_response(
                    message,
                    json!({
                        "tools": [tool("first", "first tool", empty_object_schema())],
                        "nextCursor": "page-2"
                    }),
                )),
                Some("page-2") => Some(result_response(
                    message,
                    json!({ "tools": [tool("second", "second tool", empty_object_schema())] }),
                )),
                Some(other) => panic!("unexpected cursor {other}"),
            }
        }
        _ => None,
    })
    .await;

    let tools = client.list_tools().await.unwrap();
    assert_eq!(
        tools
            .iter()
            .map(|tool| tool.name.to_string())
            .collect::<Vec<_>>(),
        vec!["first", "second"]
    );
    let pages = transport
        .sent()
        .iter()
        .filter(|message| method(message) == "tools/list")
        .count();
    assert_eq!(pages, 2);
    server.abort();
}

#[tokio::test]
async fn never_ending_cursor_is_bounded_by_max_pages() {
    let (client, _transport, server) = connect_with(|message| match method(message) {
        "initialize" => Some(result_response(
            message,
            initialize_result(&MCP_PROTOCOL_VERSION.to_string(), tools_capability()),
        )),
        "tools/list" => Some(result_response(
            message,
            json!({
                "tools": [tool("echo", "Echo text", empty_object_schema())],
                "nextCursor": "same"
            }),
        )),
        _ => None,
    })
    .await;

    let error = client.list_tools().await.unwrap_err();
    assert!(matches!(error, McpError::Protocol { .. }), "{error:?}");
    assert!(error.to_string().contains("pages"), "{error}");
    server.abort();
}

#[tokio::test]
async fn unsupported_tools_capability_is_a_structured_error() {
    let (client, _transport, server) = connect_with(|message| match method(message) {
        "initialize" => Some(result_response(
            message,
            initialize_result(&MCP_PROTOCOL_VERSION.to_string(), json!({})),
        )),
        _ => None,
    })
    .await;

    let error = client.list_tools().await.unwrap_err();
    assert!(matches!(
        error,
        McpError::UnsupportedCapability { ref capability } if capability == "tools"
    ));
    server.abort();
}

#[tokio::test]
async fn unsupported_protocol_version_is_rejected_during_handshake() {
    let (transport, handle) = fake_transport();
    let server = spawn_scripted_server(handle, |message| match method(message) {
        "initialize" => Some(result_response(
            message,
            initialize_result("1999-01-01", tools_capability()),
        )),
        _ => None,
    });

    let error = match McpClient::connect(transport, McpClientConfig::default()).await {
        Ok(_) => panic!("unknown protocol version must be rejected"),
        Err(error) => error,
    };
    assert!(matches!(
        error,
        McpError::UnsupportedProtocolVersion { ref version } if version == "1999-01-01"
    ));
    server.abort();
}

#[tokio::test]
async fn server_error_preserves_code_message_and_data() {
    let (client, _transport, server) = connect_with(|message| match method(message) {
        "initialize" => Some(result_response(
            message,
            initialize_result(&MCP_PROTOCOL_VERSION.to_string(), tools_capability()),
        )),
        "tools/call" => Some(error_response(
            message,
            -32001,
            "tool exploded",
            Some(json!({ "retry": false })),
        )),
        _ => None,
    })
    .await;

    let error = client.call_tool("echo", json!({})).await.unwrap_err();
    match error {
        McpError::Server {
            code,
            message,
            data,
        } => {
            assert_eq!(code, -32001);
            assert_eq!(message, "tool exploded");
            assert_eq!(data, Some(json!({ "retry": false })));
        }
        other => panic!("expected server error, got {other:?}"),
    }
    server.abort();
}

#[tokio::test]
async fn concurrent_calls_are_matched_by_request_id_not_arrival_order() {
    let (client, _transport, server) = connect_with(|message| match method(message) {
        "initialize" => Some(result_response(
            message,
            initialize_result(&MCP_PROTOCOL_VERSION.to_string(), tools_capability()),
        )),
        "tools/call" => {
            let name = message["params"]["name"].as_str().unwrap_or_default();
            Some(result_response(message, text_result(name)))
        }
        _ => None,
    })
    .await;
    let client = Arc::new(client);

    let first = {
        let client = client.clone();
        tokio::spawn(async move { client.call_tool("first", json!({})).await })
    };
    let second = {
        let client = client.clone();
        tokio::spawn(async move { client.call_tool("second", json!({})).await })
    };
    let first = first.await.unwrap().unwrap();
    let second = second.await.unwrap().unwrap();
    assert_eq!(
        first.content[0].as_text().map(|text| text.text.as_str()),
        Some("first")
    );
    assert_eq!(
        second.content[0].as_text().map(|text| text.text.as_str()),
        Some("second")
    );
    server.abort();
}

#[tokio::test]
async fn timeout_cleans_pending_request_and_notifies_server() {
    let (client, transport, server) = connect_with_config(
        McpClientConfig {
            request_timeout: Duration::from_millis(80),
            ..McpClientConfig::default()
        },
        |message| match method(message) {
            "initialize" => Some(result_response(
                message,
                initialize_result(&MCP_PROTOCOL_VERSION.to_string(), tools_capability()),
            )),
            "tools/call" => None,
            _ => None,
        },
    )
    .await;

    let error = client.call_tool("slow", json!({})).await.unwrap_err();
    assert!(matches!(error, McpError::Timeout { .. }), "{error:?}");
    wait_until(|| {
        transport
            .sent()
            .iter()
            .any(|message| method(message) == "notifications/cancelled")
    })
    .await;
    server.abort();
}

#[tokio::test]
async fn transport_eof_fails_in_flight_request_with_transport_closed() {
    let (client, _transport, server) = connect_with(|message| match method(message) {
        "initialize" => Some(result_response(
            message,
            initialize_result(&MCP_PROTOCOL_VERSION.to_string(), tools_capability()),
        )),
        _ => None,
    })
    .await;
    server.abort();

    let error = client.call_tool("echo", json!({})).await.unwrap_err();
    assert!(matches!(error, McpError::TransportClosed), "{error:?}");
    // 服务循环在请求失败后异步观察到 transport 关闭；允许一个调度窗口。
    wait_until(|| client.is_closed()).await;
}

#[tokio::test]
async fn server_initiated_custom_request_is_rejected_with_method_not_found() {
    let (transport, mut handle) = fake_transport();
    let incoming = handle.incoming.clone();
    let server_incoming = incoming.clone();
    let server = tokio::spawn(async move {
        while let Some(message) = handle.outgoing.recv().await {
            if method(&message) == "initialize" {
                let reply = result_response(
                    &message,
                    initialize_result(&MCP_PROTOCOL_VERSION.to_string(), tools_capability()),
                );
                let _ = server_incoming.send(reply);
            }
        }
    });
    let client = McpClient::connect(transport.clone(), McpClientConfig::default())
        .await
        .expect("handshake");

    incoming
        .send(json!({
            "jsonrpc": "2.0",
            "id": 99,
            "method": "custom/unsupported",
            "params": {}
        }))
        .unwrap();
    wait_until(|| {
        transport.sent().iter().any(|message| {
            message.get("id") == Some(&json!(99)) && message["error"]["code"] == json!(-32601)
        })
    })
    .await;
    client.shutdown().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn dropped_request_is_removed_and_signals_cancellation() {
    let (client, transport, server) = connect_with(|message| match method(message) {
        "initialize" => Some(result_response(
            message,
            initialize_result(&MCP_PROTOCOL_VERSION.to_string(), tools_capability()),
        )),
        "tools/call" => None,
        _ => None,
    })
    .await;
    let cancel = CancellationToken::new();
    let mut call = Box::pin(client.call_tool_with_cancel("slow", json!({}), Some(&cancel)));

    tokio::select! {
        result = &mut call => panic!("call should still be pending: {result:?}"),
        () = tokio::time::sleep(Duration::from_millis(30)) => {}
    }
    cancel.cancel();
    let error = call.await.unwrap_err();
    assert!(matches!(error, McpError::Cancelled { .. }), "{error:?}");
    wait_until(|| {
        transport
            .sent()
            .iter()
            .any(|message| method(message) == "notifications/cancelled")
    })
    .await;
    server.abort();
}

#[tokio::test]
async fn zero_request_timeout_is_rejected() {
    let (transport, _handle) = fake_transport();
    let error = match McpClient::connect(
        transport,
        McpClientConfig {
            request_timeout: Duration::ZERO,
            ..McpClientConfig::default()
        },
    )
    .await
    {
        Ok(_) => panic!("zero timeout must be rejected"),
        Err(error) => error,
    };
    assert!(matches!(error, McpError::InvalidArguments { .. }));
}

#[tokio::test]
async fn tool_arguments_must_be_an_object() {
    let (client, _transport, server) = connect_with(default_respond).await;
    let error = client
        .call_tool("echo", json!("not an object"))
        .await
        .unwrap_err();
    assert!(matches!(error, McpError::InvalidArguments { .. }));
    server.abort();
}

#[tokio::test]
async fn notifications_are_forwarded_to_subscribers() {
    let (transport, handle) = fake_transport();
    let incoming = handle.incoming.clone();
    let server = spawn_scripted_server(handle, |message| match method(message) {
        "initialize" => Some(result_response(
            message,
            initialize_result(&MCP_PROTOCOL_VERSION.to_string(), tools_capability()),
        )),
        _ => None,
    });
    let client = McpClient::connect(transport.clone(), McpClientConfig::default())
        .await
        .expect("handshake");
    let mut notifications = client.subscribe();

    incoming
        .send(notification("notifications/tools/list_changed", None))
        .unwrap();
    let notice = tokio::time::timeout(Duration::from_secs(2), notifications.recv())
        .await
        .expect("notification must arrive")
        .expect("notification channel open");
    assert_eq!(notice.method, "notifications/tools/list_changed");
    client.shutdown().await.unwrap();
    server.abort();
}
