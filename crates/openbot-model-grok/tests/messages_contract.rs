//! Anthropic Messages mock SSE contract。
//! 覆盖 thinking block 的 signature、reasoning/文本 item_index 与 Completed.items 对齐。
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
    DeltaChannel, ModelConfig, ModelEvent, ModelItem, ModelProtocol, ModelProvider, ModelRequest,
    SamplingParams,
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
    body
}

async fn serve(body: String) -> std::net::SocketAddr {
    let app = Router::new().route(
        "/messages",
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

fn message_start() -> Value {
    json!({
        "type": "message_start",
        "message": {
            "id": "msg_test",
            "type": "message",
            "role": "assistant",
            "content": [],
            "model": "test-model",
            "stop_reason": null,
            "usage": {
                "input_tokens": 5,
                "output_tokens": 0,
                "cache_read_input_tokens": 0,
                "cache_creation_input_tokens": 0
            }
        }
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn thinking_signature_and_text_item_indices_match_completed_items() {
    let body = sse(&[
        message_start(),
        json!({"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":"","signature":""}}),
        json!({"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"think"}}),
        json!({"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"sig"}}),
        json!({"type":"content_block_stop","index":0}),
        json!({"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}}),
        json!({"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"answer"}}),
        json!({"type":"content_block_stop","index":1}),
        json!({"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":3}}),
        json!({"type":"message_stop"}),
    ]);
    let addr = serve(body).await;
    let model = GrokModel::new(ModelConfig::new(
        ModelProtocol::Messages,
        format!("http://{addr}"),
        "test-key",
        "test-model",
    ))
    .unwrap();
    let request = ModelRequest {
        items: vec![ModelItem::user("hi")],
        params: SamplingParams {
            max_tokens: Some(64),
            ..SamplingParams::default()
        },
        ..ModelRequest::default()
    };

    let mut stream = model
        .stream(request, CancellationToken::new())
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
        ModelItem::Reasoning { text, signature, .. }
            if text == "think" && signature.as_deref() == Some("sig")
    ));
    assert!(matches!(
        &response.items[1],
        ModelItem::Assistant { content, .. } if content == "answer"
    ));
}
