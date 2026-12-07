//! 失败路径混沌测试：429/5xx/401、断流、取消、总超时。
//! 本地 mock HTTP/SSE，不依赖真实 key；断言错误分类、终态唯一与 emitted_output。
//! 真实 provider 的同类场景由 examples 下的 live smoke 手工验证。

use std::io;
use std::time::Duration;

use axum::{
    Router,
    body::Body,
    http::{StatusCode, header},
    response::Response,
    routing::post,
};
use futures_util::StreamExt;
use futures_util::stream;
use openbot_model::{
    ErrorPhase, ModelConfig, ModelError, ModelErrorKind, ModelEvent, ModelEventStream,
    ModelProtocol, ModelProvider, ModelRequest,
};
use openbot_model_grok::GrokModel;
use serde_json::json;
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

fn config(addr: std::net::SocketAddr, total_timeout: Duration) -> ModelConfig {
    let mut config = ModelConfig::new(
        ModelProtocol::ChatCompletions,
        format!("http://{addr}"),
        "test-key",
        "test-model",
    );
    config.idle_timeout = Duration::from_secs(60);
    config.total_timeout = total_timeout;
    config
}

fn request() -> ModelRequest {
    ModelRequest {
        items: vec![openbot_model::ModelItem::user("hi")],
        ..ModelRequest::default()
    }
}

async fn spawn(app: Router) -> std::net::SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    addr
}

fn status_route(status: StatusCode, headers: &'static [(&'static str, &'static str)]) -> Router {
    Router::new().route(
        "/chat/completions",
        post(move || async move {
            let mut builder = Response::builder().status(status);
            for (name, value) in headers {
                builder = builder.header(*name, *value);
            }
            builder
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({"error": {"message": "mock failure", "type": "mock"}}).to_string(),
                ))
                .unwrap()
        }),
    )
}

fn chat_delta_chunk(text: &str) -> String {
    let event = json!({
        "id": "chatcmpl_test",
        "object": "chat.completion.chunk",
        "created": 0,
        "model": "test-model",
        "choices": [{"index": 0, "delta": {"content": text}, "finish_reason": null}]
    });
    format!("data: {event}\n\n")
}

async fn drain(mut stream: ModelEventStream) -> Vec<ModelEvent> {
    let mut events = Vec::new();
    while let Some(event) = stream.next().await {
        events.push(event);
    }
    events
}

fn failed(events: &[ModelEvent]) -> &ModelError {
    let failures: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            ModelEvent::Failed { error } => Some(error),
            _ => None,
        })
        .collect();
    assert_eq!(failures.len(), 1, "expected exactly one Failed");
    assert!(
        events
            .iter()
            .all(|event| !matches!(event, ModelEvent::Completed { .. })),
        "Completed must not appear with Failed"
    );
    failures[0]
}

#[tokio::test(flavor = "multi_thread")]
async fn rate_limit_at_connect_keeps_status_and_retry_after() {
    let addr = spawn(status_route(
        StatusCode::TOO_MANY_REQUESTS,
        &[("retry-after", "3")],
    ))
    .await;
    let model = GrokModel::new(config(addr, Duration::from_secs(5))).unwrap();
    let error = model
        .stream(request(), CancellationToken::new())
        .await
        .err()
        .expect("429 must fail before the stream");

    assert_eq!(error.kind, ModelErrorKind::RateLimit);
    assert_eq!(error.phase, ErrorPhase::Headers);
    assert_eq!(error.provider_status, Some(429));
    assert_eq!(error.retry_after, Some(Duration::from_secs(3)));
    assert!(error.retryable);
    assert!(!error.emitted_output);
}

#[tokio::test(flavor = "multi_thread")]
async fn server_error_at_connect_is_retryable_unavailable() {
    let addr = spawn(status_route(StatusCode::SERVICE_UNAVAILABLE, &[])).await;
    let model = GrokModel::new(config(addr, Duration::from_secs(5))).unwrap();
    let error = model
        .stream(request(), CancellationToken::new())
        .await
        .err()
        .expect("5xx must fail before the stream");

    assert_eq!(error.kind, ModelErrorKind::Unavailable);
    assert_eq!(error.phase, ErrorPhase::Headers);
    assert_eq!(error.provider_status, Some(503));
    assert!(error.retryable);
}

#[tokio::test(flavor = "multi_thread")]
async fn auth_error_at_connect_is_not_retryable() {
    let addr = spawn(status_route(StatusCode::UNAUTHORIZED, &[])).await;
    let model = GrokModel::new(config(addr, Duration::from_secs(5))).unwrap();
    let error = model
        .stream(request(), CancellationToken::new())
        .await
        .err()
        .expect("401 must fail before the stream");

    assert_eq!(error.kind, ModelErrorKind::Auth);
    assert_eq!(error.phase, ErrorPhase::Headers);
    assert!(!error.retryable);
}

#[tokio::test(flavor = "multi_thread")]
async fn should_retry_false_header_vetoes_5xx_retry() {
    let addr = spawn(status_route(
        StatusCode::SERVICE_UNAVAILABLE,
        &[("x-should-retry", "false")],
    ))
    .await;
    let model = GrokModel::new(config(addr, Duration::from_secs(5))).unwrap();
    let error = model
        .stream(request(), CancellationToken::new())
        .await
        .err()
        .expect("5xx must fail before the stream");

    assert_eq!(error.kind, ModelErrorKind::Unavailable);
    assert!(!error.retryable);
}

#[tokio::test(flavor = "multi_thread")]
async fn mid_stream_disconnect_yields_one_failed_with_emitted_output() {
    let app = Router::new().route(
        "/chat/completions",
        post(|| async {
            // 先让 headers 和第一个 chunk 落地，再制造传输错误；否则 hyper 可能在
            // 写出 headers 前就因 body 报错而关闭连接，测试会退化成一类建连失败。
            let chunks = stream::once(async {
                Ok::<Vec<u8>, io::Error>(chat_delta_chunk("partial").into_bytes())
            })
            .chain(stream::once(async {
                tokio::time::sleep(Duration::from_millis(100)).await;
                Err(io::Error::new(io::ErrorKind::ConnectionReset, "reset"))
            }));
            Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, "text/event-stream")
                .body(Body::from_stream(chunks))
                .unwrap()
        }),
    );
    let addr = spawn(app).await;
    let model = GrokModel::new(config(addr, Duration::from_secs(5))).unwrap();
    let stream = model
        .stream(request(), CancellationToken::new())
        .await
        .unwrap();
    let events = drain(stream).await;

    let error = failed(&events);
    assert_eq!(error.kind, ModelErrorKind::Unavailable);
    assert_eq!(error.phase, ErrorPhase::Stream);
    assert!(error.retryable);
    assert!(error.emitted_output);
}

#[tokio::test(flavor = "multi_thread")]
async fn cancel_before_first_token_yields_cancelled_without_delta() {
    let app = Router::new().route(
        "/chat/completions",
        post(|| async {
            let pending = stream::pending::<Result<Vec<u8>, io::Error>>();
            Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, "text/event-stream")
                .body(Body::from_stream(pending))
                .unwrap()
        }),
    );
    let addr = spawn(app).await;
    let model = GrokModel::new(config(addr, Duration::from_secs(5))).unwrap();
    let cancel = CancellationToken::new();
    let stream = model.stream(request(), cancel.clone()).await.unwrap();
    // 连接已建立（headers 已到），但首个事件尚未消费。
    cancel.cancel();
    let events = drain(stream).await;

    assert!(events.iter().all(|event| !matches!(
        event,
        ModelEvent::Delta { .. } | ModelEvent::Completed { .. }
    )));
    let error = failed(&events);
    assert_eq!(error.kind, ModelErrorKind::Cancelled);
    assert!(!error.emitted_output);
}

#[tokio::test(flavor = "multi_thread")]
async fn cancel_after_first_delta_reports_emitted_output() {
    let app = Router::new().route(
        "/chat/completions",
        post(|| async {
            let chunks = stream::iter(vec![Ok::<Vec<u8>, io::Error>(
                chat_delta_chunk("partial").into_bytes(),
            )])
            .chain(stream::pending());
            Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, "text/event-stream")
                .body(Body::from_stream(chunks))
                .unwrap()
        }),
    );
    let addr = spawn(app).await;
    let model = GrokModel::new(config(addr, Duration::from_secs(5))).unwrap();
    let cancel = CancellationToken::new();
    let mut stream = model.stream(request(), cancel.clone()).await.unwrap();

    let mut events = Vec::new();
    while let Some(event) = stream.next().await {
        let is_delta = matches!(event, ModelEvent::Delta { .. });
        events.push(event);
        if is_delta {
            cancel.cancel();
        }
    }

    let error = failed(&events);
    assert_eq!(error.kind, ModelErrorKind::Cancelled);
    assert!(error.emitted_output);
}

#[tokio::test(flavor = "multi_thread")]
async fn total_timeout_before_output_fails_without_emitted_output() {
    let app = Router::new().route(
        "/chat/completions",
        post(|| async {
            let pending = stream::pending::<Result<Vec<u8>, io::Error>>();
            Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, "text/event-stream")
                .body(Body::from_stream(pending))
                .unwrap()
        }),
    );
    let addr = spawn(app).await;
    let model = GrokModel::new(config(addr, Duration::from_millis(150))).unwrap();
    let stream = model
        .stream(request(), CancellationToken::new())
        .await
        .unwrap();
    let events = drain(stream).await;

    let error = failed(&events);
    assert_eq!(error.kind, ModelErrorKind::Timeout);
    assert_eq!(error.phase, ErrorPhase::Stream);
    assert!(error.retryable);
    assert!(!error.emitted_output);
}

#[tokio::test(flavor = "multi_thread")]
async fn total_timeout_after_first_delta_reports_emitted_output() {
    let app = Router::new().route(
        "/chat/completions",
        post(|| async {
            let chunks = stream::iter(vec![Ok::<Vec<u8>, io::Error>(
                chat_delta_chunk("partial").into_bytes(),
            )])
            .chain(stream::pending());
            Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, "text/event-stream")
                .body(Body::from_stream(chunks))
                .unwrap()
        }),
    );
    let addr = spawn(app).await;
    let model = GrokModel::new(config(addr, Duration::from_millis(150))).unwrap();
    let stream = model
        .stream(request(), CancellationToken::new())
        .await
        .unwrap();
    let events = drain(stream).await;

    let error = failed(&events);
    assert_eq!(error.kind, ModelErrorKind::Timeout);
    assert_eq!(error.phase, ErrorPhase::Stream);
    assert!(error.emitted_output);
}

#[tokio::test(flavor = "multi_thread")]
async fn request_deadline_can_only_tighten_client_total_timeout() {
    let app = Router::new().route(
        "/chat/completions",
        post(|| async {
            let pending = stream::pending::<Result<Vec<u8>, io::Error>>();
            Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, "text/event-stream")
                .body(Body::from_stream(pending))
                .unwrap()
        }),
    );
    let addr = spawn(app).await;
    // client 允许 5s，请求只给 150ms，必须按更紧的 deadline 终止。
    let model = GrokModel::new(config(addr, Duration::from_secs(5))).unwrap();
    let mut request = request();
    request.metadata.deadline = Some(Duration::from_millis(150));
    let stream = model
        .stream(request, CancellationToken::new())
        .await
        .unwrap();
    let events = drain(stream).await;

    let error = failed(&events);
    assert_eq!(error.kind, ModelErrorKind::Timeout);
    assert_eq!(error.phase, ErrorPhase::Stream);
    assert!(!error.emitted_output);
}

#[tokio::test(flavor = "multi_thread")]
async fn connect_timeout_returns_error_before_stream() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        // 接受连接但永不回 headers，模拟建连后卡死。
        let (_socket, _) = listener.accept().await.unwrap();
        tokio::time::sleep(Duration::from_secs(5)).await;
    });

    let model = GrokModel::new(config(addr, Duration::from_millis(150))).unwrap();
    let error = model
        .stream(request(), CancellationToken::new())
        .await
        .err()
        .expect("connect timeout must fail before the stream");

    assert_eq!(error.kind, ModelErrorKind::Timeout);
    assert_eq!(error.phase, ErrorPhase::Connect);
    assert!(error.retryable);
    assert!(!error.emitted_output);
}
