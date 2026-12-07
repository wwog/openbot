use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::task::JoinHandle;

use super::*;
use crate::protocol::McpContent;
use crate::test_support::{
    FakeHandle, empty_object_schema, error_response, fake_transport, initialize_result,
    result_response, tool, tools_capability,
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
) -> (
    McpClient,
    Arc<crate::test_support::FakeTransport>,
    JoinHandle<()>,
) {
    connect_with_config(McpClientConfig::default(), respond).await
}

async fn connect_with_config(
    config: McpClientConfig,
    respond: impl FnMut(&Value) -> Option<Value> + Send + 'static,
) -> (
    McpClient,
    Arc<crate::test_support::FakeTransport>,
    JoinHandle<()>,
) {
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
            initialize_result(MCP_PROTOCOL_VERSION, tools_capability()),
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
    assert!(client.server().supports_tools());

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
        MCP_PROTOCOL_VERSION
    );
    assert_eq!(initialize["params"]["clientInfo"]["name"], "openbot");
    assert_eq!(initialize["params"]["capabilities"], json!({}));

    assert!(
        sent.iter()
            .any(|message| method(message) == "notifications/initialized"),
        "client must acknowledge initialization"
    );

    client.shutdown().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn list_tools_paginates_until_cursor_is_exhausted() {
    let (client, transport, server) = connect_with(|message| match method(message) {
        "initialize" => Some(result_response(
            message,
            initialize_result(MCP_PROTOCOL_VERSION, tools_capability()),
        )),
        "tools/list" => {
            let cursor = message["params"].get("cursor").and_then(Value::as_str);
            match cursor {
                None => Some(result_response(
                    message,
                    json!({
                        "tools": [tool("a", "A", empty_object_schema())],
                        "nextCursor": "page-2"
                    }),
                )),
                Some("page-2") => Some(result_response(
                    message,
                    json!({ "tools": [tool("b", "B", empty_object_schema())] }),
                )),
                Some(other) => panic!("unexpected cursor {other}"),
            }
        }
        _ => None,
    })
    .await;

    let tools = client.list_tools().await.unwrap();
    let names: Vec<_> = tools.iter().map(|tool| tool.name.as_str()).collect();
    assert_eq!(names, ["a", "b"]);

    let list_requests: Vec<_> = transport
        .sent()
        .into_iter()
        .filter(|message| method(message) == "tools/list")
        .collect();
    assert_eq!(list_requests.len(), 2);
    assert_eq!(list_requests[0]["params"], json!({}));
    assert_eq!(list_requests[1]["params"], json!({ "cursor": "page-2" }));

    client.shutdown().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn repeated_cursor_fails_with_protocol_error_instead_of_looping() {
    let (client, _transport, server) = connect_with(|message| match method(message) {
        "initialize" => Some(result_response(
            message,
            initialize_result(MCP_PROTOCOL_VERSION, tools_capability()),
        )),
        "tools/list" => Some(result_response(
            message,
            json!({ "tools": [], "nextCursor": "loop" }),
        )),
        _ => None,
    })
    .await;

    let error = client.list_tools().await.unwrap_err();
    assert!(
        matches!(&error, McpError::Protocol { message } if message.contains("repeated cursor")),
        "unexpected error: {error:?}"
    );

    client.shutdown().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn unsupported_tools_capability_is_a_structured_error() {
    let (client, _transport, server) = connect_with(|message| match method(message) {
        "initialize" => Some(result_response(
            message,
            initialize_result(MCP_PROTOCOL_VERSION, json!({})),
        )),
        _ => None,
    })
    .await;

    let list_error = client.list_tools().await.unwrap_err();
    assert_eq!(
        list_error,
        McpError::UnsupportedCapability {
            capability: "tools".to_owned()
        }
    );

    let call_error = client
        .call_tool("echo", json!({}))
        .await
        .expect_err("calling a tool without tools capability must fail");
    assert_eq!(
        call_error,
        McpError::UnsupportedCapability {
            capability: "tools".to_owned()
        }
    );

    client.shutdown().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn unsupported_protocol_version_is_rejected_during_handshake() {
    let (transport, handle) = fake_transport();
    let server = spawn_scripted_server(handle, |message| {
        if method(message) != "initialize" {
            return None;
        }
        Some(result_response(
            message,
            initialize_result("1999-01-01", tools_capability()),
        ))
    });

    let error = McpClient::connect(transport, McpClientConfig::default())
        .await
        .err()
        .expect("unknown protocol version must fail");
    assert_eq!(
        error,
        McpError::UnsupportedProtocolVersion {
            version: "1999-01-01".to_owned()
        }
    );

    server.abort();
}

#[tokio::test]
async fn server_error_preserves_code_message_and_data() {
    let (client, _transport, server) = connect_with(|message| match method(message) {
        "initialize" => Some(result_response(
            message,
            initialize_result(MCP_PROTOCOL_VERSION, tools_capability()),
        )),
        "tools/call" => Some(error_response(
            message,
            -32602,
            "bad arguments",
            Some(json!({ "field": "path" })),
        )),
        _ => None,
    })
    .await;

    let error = client.call_tool("echo", json!({})).await.unwrap_err();
    assert_eq!(
        error,
        McpError::Server {
            code: -32602,
            message: "bad arguments".to_owned(),
            data: Some(json!({ "field": "path" })),
        }
    );

    client.shutdown().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn concurrent_calls_are_matched_by_request_id_not_arrival_order() {
    let (transport, mut handle) = fake_transport();
    let server = tokio::spawn(async move {
        let initialize = handle.outgoing.recv().await.unwrap();
        let _ = handle.incoming.send(result_response(
            &initialize,
            initialize_result(MCP_PROTOCOL_VERSION, tools_capability()),
        ));

        let mut calls = Vec::new();
        while calls.len() < 2 {
            let message = handle.outgoing.recv().await.unwrap();
            if method(&message) == "tools/call" {
                calls.push(message);
            }
        }
        // 故意反序响应：请求关联必须按 id，而不是 FIFO。
        for call in calls.iter().rev() {
            let name = call["params"]["name"].as_str().unwrap().to_owned();
            let _ = handle
                .incoming
                .send(result_response(call, text_result(&name)));
        }
    });

    let client = Arc::new(
        McpClient::connect(transport, McpClientConfig::default())
            .await
            .unwrap(),
    );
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
    assert_eq!(first.content, vec![McpContent::Text("first".to_owned())]);
    assert_eq!(second.content, vec![McpContent::Text("second".to_owned())]);

    client.shutdown().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn timeout_cleans_pending_request_and_notifies_server() {
    let mut calls = 0;
    let (client, transport, server) = connect_with_config(
        McpClientConfig {
            request_timeout: Duration::from_millis(100),
            ..McpClientConfig::default()
        },
        move |message| match method(message) {
            "initialize" => Some(result_response(
                message,
                initialize_result(MCP_PROTOCOL_VERSION, tools_capability()),
            )),
            "tools/call" => {
                calls += 1;
                if calls == 1 {
                    None
                } else {
                    Some(result_response(message, text_result("after timeout")))
                }
            }
            _ => None,
        },
    )
    .await;

    let error = client.call_tool("echo", json!({})).await.unwrap_err();
    assert!(
        matches!(&error, McpError::Timeout { method } if method == "tools/call"),
        "unexpected error: {error:?}"
    );

    // pending 已被清理：第二次调用仍能成功，而不是拿到第一条的迟到响应。
    let second = client.call_tool("echo", json!({})).await.unwrap();
    assert_eq!(
        second.content,
        vec![McpContent::Text("after timeout".to_owned())]
    );

    let sent = transport.sent();
    let call_ids: Vec<_> = sent
        .iter()
        .filter(|message| method(message) == "tools/call")
        .map(|message| message["id"].clone())
        .collect();
    assert_eq!(call_ids.len(), 2);
    let cancelled = sent
        .iter()
        .find(|message| method(message) == "notifications/cancelled")
        .expect("timeout must send notifications/cancelled");
    assert_eq!(cancelled["params"]["requestId"], call_ids[0]);
    assert_eq!(cancelled["params"]["reason"], "timeout");

    client.shutdown().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn transport_eof_fails_in_flight_request_with_transport_closed() {
    let (transport, mut handle) = fake_transport();
    let server = tokio::spawn(async move {
        let initialize = handle.outgoing.recv().await.unwrap();
        let _ = handle.incoming.send(result_response(
            &initialize,
            initialize_result(MCP_PROTOCOL_VERSION, tools_capability()),
        ));
        let call = handle.outgoing.recv().await.unwrap();
        assert_eq!(method(&call), "tools/call");
        // 不响应直接退出，模拟 server 崩溃。
    });

    let client = McpClient::connect(transport, McpClientConfig::default())
        .await
        .unwrap();
    let error = client.call_tool("echo", json!({})).await.unwrap_err();
    assert_eq!(error, McpError::TransportClosed);
    assert!(client.is_closed());

    server.abort();
}

#[tokio::test]
async fn server_initiated_request_is_rejected_and_published_as_notification() {
    let (transport, mut handle) = fake_transport();
    let server = tokio::spawn(async move {
        while let Some(message) = handle.outgoing.recv().await {
            match method(&message) {
                "initialize" => {
                    let _ = handle.incoming.send(result_response(
                        &message,
                        initialize_result(MCP_PROTOCOL_VERSION, tools_capability()),
                    ));
                }
                "tools/list" => {
                    let _ = handle.incoming.send(json!({
                        "jsonrpc": "2.0",
                        "id": 999,
                        "method": "sampling/createMessage",
                        "params": { "messages": [] }
                    }));
                    let _ = handle
                        .incoming
                        .send(result_response(&message, json!({ "tools": [] })));
                }
                _ => {}
            }
        }
    });

    let client = McpClient::connect(transport.clone(), McpClientConfig::default())
        .await
        .unwrap();
    let mut notifications = client.subscribe();
    client.list_tools().await.unwrap();

    let notification = tokio::time::timeout(Duration::from_secs(1), notifications.recv())
        .await
        .expect("notification should arrive")
        .unwrap();
    assert_eq!(notification.method, "sampling/createMessage");

    wait_until(|| {
        transport.sent().iter().any(|message| {
            message.get("id") == Some(&json!(999)) && message["error"]["code"] == json!(-32601)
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
            initialize_result(MCP_PROTOCOL_VERSION, tools_capability()),
        )),
        // 模拟挂住的工具：永不响应。
        "tools/call" => None,
        _ => None,
    })
    .await;

    let mut call = Box::pin(client.call_tool("slow", json!({})));
    tokio::select! {
        result = &mut call => panic!("call unexpectedly completed: {result:?}"),
        () = tokio::time::sleep(Duration::from_millis(50)) => {}
    }
    assert_eq!(client.inner.state.lock().unwrap().pending.len(), 1);

    // registry 取消工具时会 abort future；pending 必须立即清理。
    drop(call);
    assert_eq!(client.inner.state.lock().unwrap().pending.len(), 0);

    wait_until(|| {
        transport.sent().iter().any(|message| {
            method(message) == "notifications/cancelled" && message["params"]["reason"] == "dropped"
        })
    })
    .await;

    client.shutdown().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn zero_request_timeout_is_rejected() {
    let (transport, _handle) = fake_transport();
    let error = McpClient::connect(
        transport,
        McpClientConfig {
            request_timeout: Duration::ZERO,
            ..McpClientConfig::default()
        },
    )
    .await
    .err()
    .expect("zero timeout must be rejected");

    assert!(matches!(error, McpError::InvalidArguments { .. }));
}

#[tokio::test]
async fn tool_arguments_must_be_an_object() {
    let (client, _transport, server) = connect_with(default_respond).await;

    let error = client
        .call_tool("echo", json!("not an object"))
        .await
        .unwrap_err();
    assert_eq!(
        error,
        McpError::InvalidArguments {
            message: "tool arguments must be a JSON object".to_owned()
        }
    );

    client.shutdown().await.unwrap();
    server.abort();
}
