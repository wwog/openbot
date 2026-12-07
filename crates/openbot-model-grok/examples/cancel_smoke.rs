//! 取消 live smoke：真实 provider 流上收到首个 delta 后取消，验证唯一 Failed(Cancelled)。
//! 从 .env 读取 DEEPSEEK_API_KEY；默认 Chat，可用 anthropic 参数。
//! 仅用于开发验证，不进入 CI。

use std::time::Instant;

use futures_util::StreamExt;
use openbot_model::{
    ModelConfig, ModelErrorKind, ModelEvent, ModelItem, ModelProtocol, ModelProvider, ModelRequest,
    SamplingParams,
};
use openbot_model_grok::GrokModel;
use tokio_util::sync::CancellationToken;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    dotenvy::dotenv().ok();
    let api_key = std::env::var("DEEPSEEK_API_KEY")
        .map_err(|_| "DEEPSEEK_API_KEY is not set (expected in .env)")?;

    let backend = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "openai".to_string());
    let protocol = match backend.as_str() {
        "openai" | "chat" => ModelProtocol::ChatCompletions,
        "anthropic" | "messages" => ModelProtocol::Messages,
        other => return Err(format!("unknown backend: {other}").into()),
    };
    let base_url = match protocol {
        ModelProtocol::Messages => "https://api.deepseek.com/anthropic",
        ModelProtocol::ChatCompletions | ModelProtocol::Responses => "https://api.deepseek.com",
    };

    let mut config = ModelConfig::new(protocol, base_url, api_key, "deepseek-chat");
    config.max_tokens = Some(256);
    let model = GrokModel::new(config)?;

    let request = ModelRequest {
        items: vec![ModelItem::user(
            "Write a detailed 500-word essay about the Rust programming language.",
        )],
        params: SamplingParams {
            max_tokens: Some(256),
            ..SamplingParams::default()
        },
        ..ModelRequest::default()
    };

    let cancel = CancellationToken::new();
    let started = Instant::now();
    let mut stream = model.stream(request, cancel.clone()).await?;
    eprintln!(
        "[cancel-smoke] protocol={} waiting for first delta",
        protocol.as_str()
    );

    let mut cancelled_after = None;
    while let Some(event) = stream.next().await {
        match event {
            ModelEvent::Delta { .. } => {
                if cancelled_after.is_none() {
                    cancelled_after = Some(started.elapsed());
                    cancel.cancel();
                }
            }
            ModelEvent::Completed { .. } => {
                return Err("stream completed before cancellation took effect".into());
            }
            ModelEvent::Failed { error } => {
                let Some(after) = cancelled_after else {
                    return Err(format!("failed before first delta: {error}").into());
                };
                if error.kind != ModelErrorKind::Cancelled {
                    return Err(format!("expected Cancelled, got {error:?}").into());
                }
                eprintln!(
                    "[cancel-smoke] cancelled after {after:?}; emitted_output={}",
                    error.emitted_output
                );
                if stream.next().await.is_some() {
                    return Err("events arrived after the terminal Failed".into());
                }
                return Ok(());
            }
            _ => {}
        }
    }
    Err("stream ended without terminal event".into())
}
