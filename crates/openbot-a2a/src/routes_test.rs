use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use http_body_util::BodyExt;
use openbot_core::ApprovalPolicy;
use openbot_testkit::fake_model::{FakeExchange, response_with_text};
use tower::ServiceExt;

use super::*;
use crate::test_support::fixture;
use crate::{A2aPart, A2aTask, JsonRpcResponse, TaskState};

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
