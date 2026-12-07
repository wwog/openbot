//! Responses 协议 contract test：本地 mock SSE，不依赖真实 key。
//! 覆盖 headers、SSE 解析、text delta、Completed 文本与 usage。
//! 只测协议层，不测 turn/工具执行。

use axum::{
    Router,
    body::Body,
    http::{StatusCode, header},
    response::Response,
    routing::post,
};
use futures_util::StreamExt;
use openbot_model::{
    DeltaChannel, ModelConfig, ModelEvent, ModelItem, ModelProtocol, ModelProvider, ModelRequest,
    SamplingParams,
};
use openbot_model_grok::GrokModel;
use serde_json::json;
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

fn sse_body() -> String {
    let events = [
        json!({
            "type": "response.created",
            "sequence_number": 0,
            "response": {
                "id": "resp_test",
                "object": "response",
                "created_at": 1234567890,
                "model": "test-model",
                "status": "in_progress",
                "output": []
            }
        }),
        json!({
            "type": "response.output_text.delta",
            "sequence_number": 1,
            "item_id": "item_test",
            "output_index": 0,
            "content_index": 0,
            "delta": "hello "
        }),
        json!({
            "type": "response.output_text.delta",
            "sequence_number": 2,
            "item_id": "item_test",
            "output_index": 0,
            "content_index": 0,
            "delta": "world"
        }),
        json!({
            "type": "response.completed",
            "sequence_number": 3,
            "response": {
                "id": "resp_test",
                "object": "response",
                "created_at": 1234567890,
                "model": "test-model",
                "status": "completed",
                "output": [{
                    "type": "message",
                    "id": "msg_test",
                    "role": "assistant",
                    "status": "completed",
                    "content": [{
                        "type": "output_text",
                        "text": "hello world",
                        "annotations": []
                    }]
                }],
                "usage": {
                    "input_tokens": 10,
                    "output_tokens": 5,
                    "total_tokens": 15,
                    "input_tokens_details": {"cached_tokens": 0},
                    "output_tokens_details": {"reasoning_tokens": 0}
                }
            }
        }),
    ];

    let mut body = String::new();
    for event in events {
        body.push_str("data: ");
        body.push_str(&event.to_string());
        body.push_str("\n\n");
    }
    body.push_str("data: [DONE]\n\n");
    body
}

async fn responses_handler() -> Response {
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/event-stream")
        .body(Body::from(sse_body()))
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn responses_stream_contract_yields_text_and_usage() {
    let app = Router::new().route("/responses", post(responses_handler));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let config = ModelConfig::new(
        ModelProtocol::Responses,
        format!("http://{addr}"),
        "test-key",
        "test-model",
    );
    let model = GrokModel::new(config).unwrap();
    let request = ModelRequest {
        items: vec![ModelItem::user("say hello")],
        params: SamplingParams {
            max_tokens: Some(16),
            ..SamplingParams::default()
        },
        ..ModelRequest::default()
    };

    let mut stream = model
        .stream(request, CancellationToken::new())
        .await
        .unwrap();
    let mut text = String::new();
    let mut completed = None;
    while let Some(event) = stream.next().await {
        match event {
            ModelEvent::Delta {
                channel: DeltaChannel::Text,
                text: delta,
                ..
            } => text.push_str(&delta),
            ModelEvent::Completed { response } => {
                completed = Some(*response);
                break;
            }
            ModelEvent::Failed { error } => panic!("unexpected failure: {error}"),
            _ => {}
        }
    }

    let response = completed.expect("completed response");
    assert_eq!(text, "hello world");
    assert_eq!(response.assistant_text(), "hello world");
    let usage = response.usage.expect("usage");
    assert_eq!(usage.prompt_tokens, 10);
    assert_eq!(usage.completion_tokens, 5);
    assert_eq!(usage.total_tokens, 15);
}
