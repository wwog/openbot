use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use http_body_util::BodyExt;
use openbot_core::ApprovalPolicy;
use openbot_testkit::fake_model::{FakeExchange, response_with_text, response_with_tool_calls};
use serde_json::{Value, json};
use tower::ServiceExt;

use super::*;
use crate::test_support::fixture;
use crate::{A2aPart, A2aTask, JsonRpcResponse, TaskState};

async fn rpc(app: &axum::Router, body: Value) -> JsonRpcResponse {
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/a2a")
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .expect("request"),
        )
        .await
        .expect("rpc response");
    assert_eq!(response.status(), StatusCode::OK);
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body");
    serde_json::from_slice(&body).expect("jsonrpc")
}

async fn get_task_http(app: &axum::Router, task_id: &str) -> A2aTask {
    let response = rpc(
        app,
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "GetTask",
            "params": { "id": task_id }
        }),
    )
    .await;
    serde_json::from_value(response.result.expect("result")).expect("task")
}

#[tokio::test]
async fn approval_continuation_over_http_reuses_same_task() {
    let call = openbot_model::ModelToolCall {
        id: "call_http_cont".to_owned(),
        name: "shell".to_owned(),
        arguments: r#"{"command":"printf http-cont"}"#.to_owned(),
    };
    let fixture = fixture(
        vec![
            FakeExchange::completed(response_with_tool_calls(vec![call])),
            FakeExchange::completed(response_with_text("http continued")),
        ],
        ApprovalPolicy::Always,
        vec!["shell"],
    )
    .await;
    let app = router(fixture.service.clone());

    let response = rpc(
        &app,
        json!({
            "jsonrpc": "2.0",
            "id": "send",
            "method": "SendMessage",
            "params": {
                "message": {
                    "role": "user",
                    "parts": [{ "kind": "text", "text": "run shell" }],
                    "messageId": "msg_http_cont"
                }
            }
        }),
    )
    .await;
    let task: A2aTask = serde_json::from_value(response.result.expect("result")).expect("task");

    let mut waiting = task.clone();
    for _ in 0..500 {
        waiting = get_task_http(&app, task.id.as_str()).await;
        if waiting.status.state == TaskState::InputRequired {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(waiting.status.state, TaskState::InputRequired);
    let approval_id =
        waiting.metadata.as_ref().expect("metadata")["pendingApprovals"][0]["approvalId"]
            .as_str()
            .expect("approval id")
            .to_owned();

    let continuation = json!({
        "jsonrpc": "2.0",
        "id": "continue",
        "method": "SendMessage",
        "params": {
            "message": {
                "role": "user",
                "parts": [{ "kind": "text", "text": "approve" }],
                "messageId": "msg_http_cont_approve",
                "contextId": task.context_id,
                "taskId": task.id,
                "metadata": {
                    "approvals": [{
                        "approvalId": approval_id,
                        "decision": "approve"
                    }]
                }
            }
        }
    });
    let response = rpc(&app, continuation.clone()).await;
    let continued: A2aTask =
        serde_json::from_value(response.result.expect("result")).expect("continued task");
    assert_eq!(continued.id, task.id);
    assert!(matches!(
        continued.status.state,
        TaskState::Working | TaskState::Completed
    ));

    let mut completed = continued;
    for _ in 0..500 {
        completed = get_task_http(&app, task.id.as_str()).await;
        if completed.status.state == TaskState::Completed {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(completed.status.state, TaskState::Completed);
    assert_eq!(
        completed.artifacts[0].parts,
        vec![A2aPart::text("http continued")]
    );

    // 同一续接 messageId 重试必须返回同一 task。
    let response = rpc(&app, continuation).await;
    let retried: A2aTask =
        serde_json::from_value(response.result.expect("result")).expect("retried task");
    assert_eq!(retried.id, task.id);
}

#[tokio::test]
async fn agent_card_and_jsonrpc_are_exposed_over_http() {
    let fixture = fixture(
        vec![FakeExchange::completed(response_with_text("http answer"))],
        ApprovalPolicy::Never,
        Vec::new(),
    )
    .await;
    let app = router(fixture.service.clone());

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/.well-known/agent-card.json")
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("card");
    assert_eq!(response.status(), StatusCode::OK);
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body");
    let card: serde_json::Value = serde_json::from_slice(&body).expect("card json");
    assert_eq!(card["name"], "OpenBot");
    assert_eq!(card["protocolVersion"], "1.0");

    let response = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/a2a")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"jsonrpc":"2.0","id":1,"method":"SendMessage","params":{"message":{"role":"user","parts":[{"kind":"text","text":"hello http"}],"messageId":"msg_http"}}}"#,
                ))
                .expect("request"),
        )
        .await
        .expect("rpc");
    assert_eq!(response.status(), StatusCode::OK);
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body");
    let response: JsonRpcResponse = serde_json::from_slice(&body).expect("jsonrpc");
    let task: A2aTask = serde_json::from_value(response.result.expect("result")).expect("task");
    assert_eq!(task.status.state, TaskState::Submitted);
    assert_eq!(task.history[0].parts, vec![A2aPart::text("hello http")]);
}

#[tokio::test]
async fn streaming_sse_and_last_event_id_reconnect() {
    let fixture = fixture(
        vec![FakeExchange::completed(response_with_text("sse answer"))],
        ApprovalPolicy::Never,
        Vec::new(),
    )
    .await;
    let app = router(fixture.service.clone());
    let body = r#"{"jsonrpc":"2.0","id":"stream","method":"SendStreamingMessage","params":{"message":{"role":"user","parts":[{"kind":"text","text":"stream over http"}],"messageId":"msg_stream_http"}}}"#;
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/a2a")
                .header("content-type", "application/json")
                .body(Body::from(body))
                .expect("request"),
        )
        .await
        .expect("stream response");
    assert_eq!(response.status(), StatusCode::OK);
    let content_type = response
        .headers()
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    assert!(content_type.contains("text/event-stream"), "{content_type}");
    let (raw, last_id) = read_until_completed(response).await;
    assert!(raw.contains("data: {"), "{raw}");
    assert!(raw.contains("\"artifacts\""), "{raw}");
    assert!(last_id > 0);

    let record = fixture
        .service
        .tasks()
        .get_by_message(&openbot_core::ClientMsgId::from_string("msg_stream_http"))
        .await
        .expect("record")
        .expect("task");
    let subscribe = format!(
        r#"{{"jsonrpc":"2.0","id":"resume","method":"SubscribeToTask","params":{{"id":"{}"}}}}"#,
        record.task_id
    );
    let response = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/a2a")
                .header("content-type", "application/json")
                .header("last-event-id", last_id.to_string())
                .body(Body::from(subscribe))
                .expect("request"),
        )
        .await
        .expect("resume response");
    let (raw, _) = read_until_completed(response).await;
    assert!(raw.contains("\"state\":\"completed\""), "{raw}");
}

async fn read_until_completed(response: axum::response::Response) -> (String, u64) {
    let mut body = response.into_body();
    let mut raw = String::new();
    let future = async {
        loop {
            let frame = body.frame().await.expect("frame").expect("data frame");
            if let Ok(data) = frame.into_data() {
                raw.push_str(&String::from_utf8_lossy(&data));
                if raw.contains("\"state\":\"completed\"") {
                    return;
                }
            }
        }
    };
    tokio::time::timeout(std::time::Duration::from_secs(5), future)
        .await
        .expect("sse timeout");
    let last_id = raw
        .lines()
        .filter_map(|line| line.strip_prefix("id: "))
        .filter_map(|value| value.trim().parse::<u64>().ok())
        .next_back()
        .unwrap_or(0);
    (raw, last_id)
}

#[tokio::test]
async fn bearer_auth_protects_jsonrpc_but_not_agent_card() {
    let fixture = fixture(
        vec![FakeExchange::completed(response_with_text("authorized"))],
        ApprovalPolicy::Never,
        Vec::new(),
    )
    .await;
    let app = router_with_config(
        fixture.service.clone(),
        crate::A2aEdgeConfig {
            bearer_token: Some("a2a-secret".to_owned()),
            rate_limit: None,
        },
    );

    let card = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/.well-known/agent-card.json")
                .body(Body::empty())
                .expect("card"),
        )
        .await
        .expect("card response");
    assert_eq!(card.status(), StatusCode::OK);

    let missing = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/a2a")
                .header("content-type", "application/json")
                .body(Body::from("{}"))
                .expect("request"),
        )
        .await
        .expect("missing auth");
    assert_eq!(missing.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        missing
            .headers()
            .get("www-authenticate")
            .and_then(|value| value.to_str().ok()),
        Some("Bearer realm=\"openbot-a2a\"")
    );
    let body = axum::body::to_bytes(missing.into_body(), usize::MAX)
        .await
        .expect("body");
    let response: JsonRpcResponse = serde_json::from_slice(&body).expect("jsonrpc");
    assert_eq!(response.error.expect("error").code, codes::AUTH_REQUIRED);

    let wrong = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/a2a")
                .header("content-type", "application/json")
                .header("authorization", "Bearer wrong")
                .body(Body::from("{}"))
                .expect("request"),
        )
        .await
        .expect("wrong auth");
    assert_eq!(wrong.status(), StatusCode::UNAUTHORIZED);

    let stream_missing = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/a2a")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"jsonrpc":"2.0","id":1,"method":"SendStreamingMessage","params":{}}"#,
                ))
                .expect("request"),
        )
        .await
        .expect("stream auth");
    assert_eq!(stream_missing.status(), StatusCode::UNAUTHORIZED);

    let response = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/a2a")
                .header("content-type", "application/json")
                .header("authorization", "Bearer a2a-secret")
                .body(Body::from(
                    r#"{"jsonrpc":"2.0","id":1,"method":"SendMessage","params":{"message":{"role":"user","parts":[{"kind":"text","text":"hello"}],"messageId":"msg_auth"}}}"#,
                ))
                .expect("request"),
        )
        .await
        .expect("authorized");
    assert_eq!(response.status(), StatusCode::OK);
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body");
    let response: JsonRpcResponse = serde_json::from_slice(&body).expect("jsonrpc");
    let task: A2aTask = serde_json::from_value(response.result.expect("result")).expect("task");
    assert_eq!(task.status.state, TaskState::Submitted);
}

#[tokio::test]
async fn rate_limit_returns_429_with_retry_after_and_resets() {
    let fixture = fixture(Vec::new(), ApprovalPolicy::Never, Vec::new()).await;
    let app = router_with_config(
        fixture.service.clone(),
        crate::A2aEdgeConfig {
            bearer_token: None,
            rate_limit: Some(crate::RateLimitConfig::new(
                2,
                std::time::Duration::from_millis(80),
            )),
        },
    );

    for _ in 0..2 {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/a2a")
                    .header("content-type", "application/json")
                    .body(Body::from("{}"))
                    .expect("request"),
            )
            .await
            .expect("allowed");
        assert_eq!(response.status(), StatusCode::OK);
    }
    let limited = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/a2a")
                .header("content-type", "application/json")
                .body(Body::from("{}"))
                .expect("request"),
        )
        .await
        .expect("limited");
    assert_eq!(limited.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(limited.headers().get("retry-after").is_some());
    let body = axum::body::to_bytes(limited.into_body(), usize::MAX)
        .await
        .expect("body");
    let response: JsonRpcResponse = serde_json::from_slice(&body).expect("jsonrpc");
    assert_eq!(response.error.expect("error").code, codes::RATE_LIMITED);

    // Agent Card 不占限流桶。
    let card = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/.well-known/agent-card.json")
                .body(Body::empty())
                .expect("card"),
        )
        .await
        .expect("card");
    assert_eq!(card.status(), StatusCode::OK);

    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    let reset = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/a2a")
                .header("content-type", "application/json")
                .body(Body::from("{}"))
                .expect("request"),
        )
        .await
        .expect("reset");
    assert_eq!(reset.status(), StatusCode::OK);
}

/// 编译期确保边缘策略类型从 crate 根导出。
#[allow(dead_code)]
fn edge_config_is_public(config: crate::A2aEdgeConfig) -> crate::A2aEdgeConfig {
    config
}
