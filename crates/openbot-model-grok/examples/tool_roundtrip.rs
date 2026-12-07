//! 手动协议探针：验证 tool_call → tool_result → 最终回答的完整往返。
//! 从 .env 读取 DEEPSEEK_API_KEY；不打印密钥。
//! 仅用于开发验证，不进入 CI。

use std::io::{self, Write};

use futures_util::StreamExt;
use openbot_model::{
    ChatMessage, ChatRole, ModelConfig, ModelEvent, ModelProtocol, ModelRequest, ModelToolCall,
    ToolChoice, ToolDefinition,
};
use openbot_model_grok::{GrokModel, ModelStream};
use serde_json::json;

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

    let config = ModelConfig::new(protocol, base_url, api_key, "deepseek-flash");
    let model = GrokModel::new(config)?;

    let tool = ToolDefinition {
        name: "get_weather".to_string(),
        description: Some("Get the current weather for a city.".to_string()),
        parameters: json!({
            "type": "object",
            "properties": {"city": {"type": "string"}},
            "required": ["city"]
        }),
    };
    let prompt = "Use the get_weather tool to check the weather in Paris. Do not answer directly.";

    eprintln!("[roundtrip] protocol={} first request", protocol.as_str());
    let first = ModelRequest {
        system: Some("You are a concise assistant.".to_string()),
        messages: vec![ChatMessage::new(ChatRole::User, prompt)],
        tools: vec![tool.clone()],
        tool_choice: Some(ToolChoice::Auto),
        max_tokens: Some(128),
        temperature: None,
    };
    let (first_text, tool_calls) = drain(model.stream(first).await?).await?;
    if tool_calls.is_empty() {
        return Err("model did not emit a tool call".into());
    }
    let call_id = tool_calls[0].id.clone();
    let call_name = tool_calls[0].name.clone();
    let call_arguments = tool_calls[0].arguments.clone();
    eprintln!(
        "[roundtrip] tool_call id={} name={} args={}",
        call_id, call_name, call_arguments
    );

    let tool_result = r#"{"city":"Paris","temperature_c":18,"condition":"clear","source":"demo"}"#;
    eprintln!("[roundtrip] sending tool_result and asking for final answer");
    let second = ModelRequest {
        system: Some("You are a concise assistant.".to_string()),
        messages: vec![
            ChatMessage::new(ChatRole::User, prompt),
            ChatMessage::assistant_with_tools(first_text, tool_calls),
            ChatMessage::tool_result(call_id, tool_result),
        ],
        tools: vec![tool],
        tool_choice: Some(ToolChoice::Auto),
        max_tokens: Some(128),
        temperature: None,
    };
    let _ = drain(model.stream(second).await?).await?;
    Ok(())
}

async fn drain(
    mut stream: ModelStream,
) -> Result<(String, Vec<ModelToolCall>), Box<dyn std::error::Error>> {
    let mut text = String::new();
    while let Some(event) = stream.next().await {
        match event {
            ModelEvent::TextDelta(delta) => {
                print!("{delta}");
                io::stdout().flush()?;
                text.push_str(&delta);
            }
            ModelEvent::Completed {
                text: completed,
                tool_calls,
                ..
            } => {
                if text.is_empty() {
                    print!("{completed}");
                    io::stdout().flush()?;
                    text = completed;
                }
                println!();
                return Ok((text, tool_calls));
            }
            ModelEvent::Failed {
                message,
                retryable,
                status_code,
            } => {
                return Err(format!(
                    "model failed status={status_code:?} retryable={retryable}: {message}"
                )
                .into());
            }
            _ => {}
        }
    }
    Err("stream ended without Completed".into())
}
