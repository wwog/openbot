//! Responses 协议 contract test：本地 mock SSE，不依赖真实 key。
//! 覆盖 headers、SSE 解析、text/reasoning delta、hosted tool 事件与终态 items 序号。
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
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

fn sse_from(events: &[Value]) -> String {
    let mut body = String::new();
    for event in events {
        body.push_str("data: ");
        body.push_str(&event.to_string());
        body.push_str("\n\n");
    }
    body.push_str("data: [DONE]\n\n");
    body
}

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

    sse_from(&events)
}

async fn spawn(body: String) -> std::net::SocketAddr {
    let app = Router::new().route(
        "/responses",
        post(move || {
            let body = body.clone();
            async move {
                Response::builder()
                    .status(StatusCode::OK)
                    .header(header::CONTENT_TYPE, "text/event-stream")
                    .body(Body::from(body))
                    .unwrap()
            }
        }),
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    addr
}

fn model_for(addr: std::net::SocketAddr) -> GrokModel {
    GrokModel::new(ModelConfig::new(
        ModelProtocol::Responses,
        format!("http://{addr}"),
        "test-key",
        "test-model",
    ))
    .unwrap()
}

fn request() -> ModelRequest {
    ModelRequest {
        items: vec![ModelItem::user("say hello")],
        params: SamplingParams {
            max_tokens: Some(16),
            ..SamplingParams::default()
        },
        ..ModelRequest::default()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn responses_stream_contract_yields_text_and_usage() {
    let addr = spawn(sse_body()).await;
    let model = model_for(addr);

    let mut stream = model
        .stream(request(), CancellationToken::new())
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

#[tokio::test(flavor = "multi_thread")]
async fn reasoning_and_hosted_tool_item_indices_match_completed_items() {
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
            "type": "response.reasoning_summary_text.delta",
            "sequence_number": 1,
            "item_id": "rs_test",
            "output_index": 0,
            "summary_index": 0,
            "delta": "think"
        }),
        json!({
            "type": "response.web_search_call.in_progress",
            "sequence_number": 2,
            "item_id": "ws_test",
            "output_index": 1
        }),
        json!({
            "type": "response.output_item.done",
            "sequence_number": 3,
            "output_index": 1,
            "item": {
                "type": "web_search_call",
                "id": "ws_test",
                "status": "completed",
                "action": {"type": "search", "query": "weather", "sources": []}
            }
        }),
        json!({
            "type": "response.output_text.delta",
            "sequence_number": 4,
            "item_id": "msg_test",
            "output_index": 2,
            "content_index": 0,
            "delta": "answer"
        }),
        json!({
            "type": "response.completed",
            "sequence_number": 5,
            "response": {
                "id": "resp_test",
                "object": "response",
                "created_at": 1234567890,
                "model": "test-model",
                "status": "completed",
                "output": [
                    {
                        "type": "reasoning",
                        "id": "rs_test",
                        "summary": [{"type": "summary_text", "text": "think"}]
                    },
                    {
                        "type": "web_search_call",
                        "id": "ws_test",
                        "status": "completed",
                        "action": {"type": "search", "query": "weather", "sources": []}
                    },
                    {
                        "type": "message",
                        "id": "msg_test",
                        "role": "assistant",
                        "status": "completed",
                        "content": [{
                            "type": "output_text",
                            "text": "answer",
                            "annotations": []
                        }]
                    }
                ]
            }
        }),
    ];
    let addr = spawn(sse_from(&events)).await;
    let model = model_for(addr);

    let mut stream = model
        .stream(request(), CancellationToken::new())
        .await
        .unwrap();
    let mut deltas = Vec::new();
    let mut backend_started = 0;
    let mut completed = None;
    while let Some(event) = stream.next().await {
        match event {
            ModelEvent::Delta {
                item_index,
                part_index,
                channel,
                text,
            } => deltas.push((item_index, part_index, channel, text)),
            ModelEvent::BackendToolCallStarted { name, .. } if name == "web_search" => {
                backend_started += 1;
            }
            ModelEvent::Completed { response } => {
                completed = Some(*response);
                break;
            }
            ModelEvent::Failed { error } => panic!("unexpected failure: {error}"),
            _ => {}
        }
    }

    assert_eq!(backend_started, 1);
    assert_eq!(
        deltas,
        vec![
            (0, 0, DeltaChannel::Reasoning, "think".to_string()),
            // reasoning item + backend tool item precede the assistant item.
            (2, 0, DeltaChannel::Text, "answer".to_string()),
        ]
    );
    let response = completed.expect("completed response");
    assert_eq!(response.items.len(), 3);
    assert!(matches!(&response.items[0], ModelItem::Reasoning { text, .. } if text == "think"));
    assert!(matches!(
        &response.items[1],
        ModelItem::BackendToolCall { provider_state }
            if provider_state.kind == "backend_tool_call"
    ));
    assert!(matches!(
        &response.items[2],
        ModelItem::Assistant { content, .. } if content == "answer"
    ));
}
