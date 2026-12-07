//! 图片 live smoke：把 1x1 PNG 作为 user content 发送，验证真实 provider 的图片映射。
//! 从 .env 读取 DEEPSEEK_API_KEY；默认 Chat，可用 --backend anthropic。
//! 仅用于开发验证，不进入 CI；provider 不支持图片时会得到 Failed，不是映射失败。

use std::io::{self, Write};

use futures_util::StreamExt;
use openbot_model::{
    ContentPart, DeltaChannel, ImageSource, ModelConfig, ModelEvent, ModelItem, ModelProtocol,
    ModelProvider, ModelRequest, SamplingParams,
};
use openbot_model_grok::GrokModel;
use tokio_util::sync::CancellationToken;

/// 1x1 透明 PNG，足够触发图片解析与上行映射。
const TINY_PNG_BASE64: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    dotenvy::dotenv().ok();
    let api_key = std::env::var("DEEPSEEK_API_KEY")
        .map_err(|_| "DEEPSEEK_API_KEY is not set (expected in .env)")?;

    let mut args = std::env::args().skip(1);
    let backend = args.next().unwrap_or_else(|| "openai".to_string());
    let protocol = match backend.as_str() {
        "openai" | "chat" => ModelProtocol::ChatCompletions,
        "anthropic" | "messages" => ModelProtocol::Messages,
        other => return Err(format!("unknown backend: {other}").into()),
    };
    let base_url = match protocol {
        ModelProtocol::Messages => "https://api.deepseek.com/anthropic",
        ModelProtocol::ChatCompletions | ModelProtocol::Responses => "https://api.deepseek.com",
    };

    let mut config = ModelConfig::new(protocol, base_url, api_key, "deepseek-flash");
    config.max_tokens = Some(256);
    let model = GrokModel::new(config)?;

    let request = ModelRequest {
        items: vec![ModelItem::User {
            parts: vec![
                ContentPart::Text(
                    "What is in this image? Answer in one short sentence.".to_string(),
                ),
                ContentPart::Image(openbot_model::ImageContent {
                    media_type: "image/png".to_string(),
                    source: ImageSource::Base64(TINY_PNG_BASE64.to_string()),
                }),
            ],
        }],
        params: SamplingParams {
            max_tokens: Some(256),
            ..SamplingParams::default()
        },
        ..ModelRequest::default()
    };

    eprintln!(
        "[image-smoke] protocol={} base_url={base_url}",
        protocol.as_str()
    );
    let mut stream = model.stream(request, CancellationToken::new()).await?;
    while let Some(event) = stream.next().await {
        match event {
            ModelEvent::Delta {
                channel: DeltaChannel::Text,
                text,
                ..
            } => {
                print!("{text}");
                io::stdout().flush()?;
            }
            ModelEvent::Completed { response } => {
                println!();
                eprintln!(
                    "[image-smoke] completed stop={:?} usage={:?}",
                    response.stop, response.usage
                );
                return Ok(());
            }
            ModelEvent::Failed { error } => {
                eprintln!(
                    "[image-smoke] failed kind={:?} phase={:?} status={:?}: {}",
                    error.kind, error.phase, error.provider_status, error.message
                );
                return Err("provider rejected the image request".into());
            }
            _ => {}
        }
    }
    Err("stream ended without Completed".into())
}
