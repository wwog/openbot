//! Hosted tool live smoke：真实 Responses provider 上验证 web_search 事件与终态映射。
//! 需要 OPENBOT_HOSTED_TOOL_API_KEY；可选 OPENBOT_HOSTED_TOOL_BASE_URL / _MODEL。
//! 未配置 key 时跳过；provider 不支持 hosted tool 时会得到 Failed，不是映射失败。

use std::io::{self, Write};

use futures_util::StreamExt;
use openbot_model::{
    DeltaChannel, HostedTool, ModelConfig, ModelEvent, ModelItem, ModelProtocol, ModelProvider,
    ModelRequest, SamplingParams,
};
use openbot_model_grok::GrokModel;
use tokio_util::sync::CancellationToken;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    dotenvy::dotenv().ok();
    let Some(api_key) = std::env::var("OPENBOT_HOSTED_TOOL_API_KEY")
        .ok()
        .filter(|key| !key.is_empty())
    else {
        eprintln!(
            "[hosted-smoke] skipped: set OPENBOT_HOSTED_TOOL_API_KEY (and optionally \
             OPENBOT_HOSTED_TOOL_BASE_URL / OPENBOT_HOSTED_TOOL_MODEL)"
        );
        return Ok(());
    };
    let base_url = std::env::var("OPENBOT_HOSTED_TOOL_BASE_URL")
        .unwrap_or_else(|_| "https://api.x.ai/v1".to_string());
    let model_name =
        std::env::var("OPENBOT_HOSTED_TOOL_MODEL").unwrap_or_else(|_| "grok-4-fast".to_string());

    let mut config = ModelConfig::new(
        ModelProtocol::Responses,
        base_url.clone(),
        api_key,
        model_name.clone(),
    );
    config.max_tokens = Some(256);
    let model = GrokModel::new(config)?;

    let request = ModelRequest {
        items: vec![ModelItem::user(
            "Search the web for the latest Rust release and answer in one short sentence.",
        )],
        hosted_tools: vec![HostedTool::WebSearch { filters: None }],
        params: SamplingParams {
            max_tokens: Some(256),
            ..SamplingParams::default()
        },
        ..ModelRequest::default()
    };

    eprintln!("[hosted-smoke] model={model_name} base_url={base_url}");
    let mut stream = model.stream(request, CancellationToken::new()).await?;
    let mut saw_backend_call = false;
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
            ModelEvent::BackendToolCallStarted { name, call_id } => {
                saw_backend_call = true;
                eprintln!("\n[hosted-smoke] backend tool started name={name} call_id={call_id}");
            }
            ModelEvent::BackendToolCallCompleted { name, call_id, .. } => {
                eprintln!("\n[hosted-smoke] backend tool completed name={name} call_id={call_id}");
            }
            ModelEvent::Diagnostic { kind, payload } => {
                eprintln!("\n[hosted-smoke] diagnostic kind={kind:?} payload={payload}");
            }
            ModelEvent::Completed { response } => {
                println!();
                let backend_items = response
                    .items
                    .iter()
                    .filter(|item| matches!(item, ModelItem::BackendToolCall { .. }))
                    .count();
                eprintln!(
                    "[hosted-smoke] completed stop={:?} backend_items={backend_items} usage={:?}",
                    response.stop, response.usage
                );
                if !saw_backend_call && backend_items == 0 {
                    eprintln!(
                        "[hosted-smoke] note: provider answered without a hosted tool call \
                         (model may choose not to search)"
                    );
                }
                return Ok(());
            }
            ModelEvent::Failed { error } => {
                eprintln!(
                    "[hosted-smoke] failed kind={:?} phase={:?} status={:?}: {}",
                    error.kind, error.phase, error.provider_status, error.message
                );
                return Err("provider rejected the hosted tool request".into());
            }
            _ => {}
        }
    }
    Err("stream ended without Completed".into())
}
