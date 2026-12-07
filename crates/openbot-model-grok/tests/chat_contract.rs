//! Chat Completions mock SSE contract。
//! 覆盖 reasoning/文本的 item_index 与 Completed.items 对齐、Freeform 降级诊断。
//! 不依赖真实 key；只测协议层，不测 turn/工具执行。

use axum::{
    Router,
    body::Body,
    http::{StatusCode, header},
    response::Response,
    routing::post,
};
use futures_util::StreamExt;
use openbot_model::{
    DeltaChannel, DiagnosticKind, ModelConfig, ModelEvent, ModelItem, ModelProtocol, ModelProvider,
    ModelRequest, SamplingParams, ToolDefinition,
};
use openbot_model_grok::GrokModel;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

fn sse(events: &[Value]) -> String {
    let mut body = String::new();
    for event in events {
        body.push_str("data: ");
        body.push_str(&event.to_string());
        body.push_str("\n\n");
    }
    body.push_str("data: [DONE]\n\n");
    body
}

fn chat_chunk(delta: Value) -> Value {
    json!({
        "id": "chatcmpl_test",
        "object": "chat.completion.chunk",
        "created": 0,
        "model": "test-model",
        "choices": [{"index": 0, "delta": delta, "finish_reason": null}]
    })
}

fn finish_chunk() -> Value {
    json!({
        "id": "chatcmpl_test",
        "object": "chat.completion.chunk",
        "created": 0,
        "model": "test-model",
        "choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]
    })
}

async fn serve(body: String) -> std::net::SocketAddr {
    let app = Router::new().route(
        "/chat/completions",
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

async fn model_for(body: String) -> GrokModel {
    let addr = serve(body).await;
    GrokModel::new(ModelConfig::new(
        ModelProtocol::ChatCompletions,
        format!("http://{addr}"),
        "test-key",
        "test-model",
    ))
    .unwrap()
}

fn request() -> ModelRequest {
    ModelRequest {
        items: vec![ModelItem::user("hi")],
        params: SamplingParams {
            max_tokens: Some(64),
            ..SamplingParams::default()
        },
        ..ModelRequest::default()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn reasoning_then_text_item_indices_match_completed_items() {
    let body = sse(&[
        chat_chunk(json!({"role": "assistant", "reasoning_content": "think"})),
        chat_chunk(json!({"content": "answer"})),
        finish_chunk(),
    ]);
    let model = model_for(body).await;
    let mut stream = model
        .stream(request(), CancellationToken::new())
        .await
        .unwrap();

    let mut deltas = Vec::new();
    let mut completed = None;
    while let Some(event) = stream.next().await {
        match event {
            ModelEvent::Delta {
                item_index,
                part_index,
                channel,
                text,
            } => deltas.push((item_index, part_index, channel, text)),
            ModelEvent::Completed { response } => {
                completed = Some(*response);
                break;
            }
            ModelEvent::Failed { error } => panic!("unexpected failure: {error}"),
            _ => {}
        }
    }

    assert_eq!(
        deltas,
        vec![
            (0, 0, DeltaChannel::Reasoning, "think".to_string()),
            (1, 0, DeltaChannel::Text, "answer".to_string()),
        ]
    );
    let response = completed.expect("completed response");
    assert_eq!(response.items.len(), 2);
    assert!(matches!(
        &response.items[0],
        ModelItem::Reasoning { text, .. } if text == "think"
    ));
    assert!(matches!(
        &response.items[1],
        ModelItem::Assistant { content, .. } if content == "answer"
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn freeform_tool_is_reported_as_degraded_before_started() {
    let body = sse(&[chat_chunk(json!({"content": "ok"})), finish_chunk()]);
    let model = model_for(body).await;
    let request = ModelRequest {
        items: vec![ModelItem::user("patch it")],
        tools: vec![ToolDefinition::Freeform {
            name: "apply_patch".to_string(),
            description: None,
            format: "patch".to_string(),
        }],
        ..ModelRequest::default()
    };
    let mut stream = model
        .stream(request, CancellationToken::new())
        .await
        .unwrap();

    let first = stream.next().await.expect("degraded diagnostic");
    let ModelEvent::Diagnostic { kind, payload } = first else {
        panic!("expected diagnostic first, got {first:?}");
    };
    assert_eq!(kind, DiagnosticKind::Degraded);
    assert_eq!(payload["feature"], "freeform_tools");
    assert_eq!(payload["tool"], "apply_patch");

    let second = stream.next().await.expect("started");
    assert!(matches!(second, ModelEvent::Started { .. }));
}
