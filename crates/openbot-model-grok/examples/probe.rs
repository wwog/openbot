//! 手动协议探针：用真实 provider 验证 OpenAI Chat / Anthropic Messages 流。
//! 从 .env 读取 DEEPSEEK_API_KEY；不打印密钥。
//! 仅用于开发验证，不进入 CI。

use std::io::{self, Write};
use std::time::Instant;

use futures_util::StreamExt;
use openbot_model::{
    DeltaChannel, ModelConfig, ModelEvent, ModelItem, ModelProtocol, ModelProvider, ModelRequest,
    SamplingParams, ToolChoice, ToolDefinition,
};
use openbot_model_grok::GrokModel;
use serde_json::json;
use tokio_util::sync::CancellationToken;

const DEFAULT_PROMPT: &str = "用一句中文介绍你自己。";
const DEFAULT_MODEL: &str = "deepseek-flash";

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    dotenvy::dotenv().ok();

    let mut args = Args::parse()?;
    if args.tool_demo && args.prompt == DEFAULT_PROMPT {
        args.prompt =
            "Use the get_weather tool to check the weather in Paris. Do not answer directly."
                .to_string();
    }
    let api_key = std::env::var("DEEPSEEK_API_KEY")
        .map_err(|_| "DEEPSEEK_API_KEY is not set (expected in .env)")?;

    let protocol = args.protocol()?;
    let base_url = args.base_url.clone().unwrap_or_else(|| match protocol {
        ModelProtocol::Messages => "https://api.deepseek.com/anthropic".to_string(),
        ModelProtocol::ChatCompletions | ModelProtocol::Responses => {
            "https://api.deepseek.com".to_string()
        }
    });

    let mut config = ModelConfig::new(protocol, base_url.clone(), api_key, args.model.clone());
    config.max_tokens = Some(args.max_tokens);
    config.temperature = args.temperature;

    let model = GrokModel::new(config)?;
    eprintln!(
        "probe: protocol={} model={} base_url={} max_tokens={}",
        protocol.as_str(),
        args.model,
        base_url,
        args.max_tokens
    );

    let mut items = Vec::new();
    if let Some(system) = args.system.clone() {
        items.push(ModelItem::system(system));
    }
    items.push(ModelItem::user(args.prompt.clone()));

    let request = ModelRequest {
        items,
        tools: if args.tool_demo {
            vec![ToolDefinition::Function {
                name: "get_weather".to_string(),
                description: Some("Get the current weather for a city.".to_string()),
                parameters: json!({
                    "type": "object",
                    "properties": {"city": {"type": "string"}},
                    "required": ["city"]
                }),
            }]
        } else {
            Vec::new()
        },
        tool_choice: args.tool_demo.then_some(ToolChoice::Auto),
        params: SamplingParams {
            max_tokens: Some(args.max_tokens),
            temperature: args.temperature,
            ..SamplingParams::default()
        },
        ..ModelRequest::default()
    };

    let started = Instant::now();
    let mut stream = model.stream(request, CancellationToken::new()).await?;
    let mut printed_text = false;
    let mut failed = false;

    while let Some(event) = stream.next().await {
        match event {
            ModelEvent::Started { .. } => eprintln!("[started]"),
            ModelEvent::ResponseStarted { message_id, .. } => {
                eprintln!("[response started: {message_id:?}]")
            }
            ModelEvent::Delta {
                channel,
                text,
                part_index,
                ..
            } => match channel {
                DeltaChannel::Text => {
                    print!("{text}");
                    io::stdout().flush()?;
                    printed_text = true;
                }
                DeltaChannel::Reasoning if args.show_reasoning => eprint!("{text}"),
                DeltaChannel::Reasoning => {}
                DeltaChannel::Narration => eprint!("[narration:{part_index}] {text}"),
            },
            ModelEvent::ToolCallDelta { name, .. } => {
                if let Some(name) = name {
                    eprintln!("\n[tool call delta: {name}]");
                }
            }
            ModelEvent::BackendToolCallStarted { name, .. } => {
                eprintln!("\n[backend tool started: {name}]");
            }
            ModelEvent::BackendToolCallCompleted { name, .. } => {
                eprintln!("\n[backend tool completed: {name}]");
            }
            ModelEvent::Diagnostic { kind, .. } => {
                if args.show_reasoning {
                    eprintln!("\n[diagnostic: {kind:?}]");
                }
            }
            ModelEvent::Completed { response } => {
                if !printed_text {
                    print!("{}", response.assistant_text());
                }
                println!();
                eprintln!(
                    "[completed +{}ms] stop={:?} tool_calls={} usage={:?}",
                    started.elapsed().as_millis(),
                    response.stop,
                    response.tool_calls().len(),
                    response.usage
                );
                for call in response.tool_calls() {
                    eprintln!(
                        "  tool_call id={} name={} args={}",
                        call.id, call.name, call.arguments
                    );
                }
                break;
            }
            ModelEvent::Failed { error } => {
                eprintln!(
                    "\n[failed +{}ms] kind={:?} phase={:?} retryable={}: {}",
                    started.elapsed().as_millis(),
                    error.kind,
                    error.phase,
                    error.retryable,
                    error.message
                );
                failed = true;
                break;
            }
        }
    }

    if failed {
        std::process::exit(1);
    }
    Ok(())
}

struct Args {
    backend: String,
    base_url: Option<String>,
    model: String,
    prompt: String,
    system: Option<String>,
    max_tokens: u32,
    temperature: Option<f32>,
    show_reasoning: bool,
    tool_demo: bool,
}

impl Args {
    fn parse() -> Result<Self, Box<dyn std::error::Error>> {
        let mut parsed = Self {
            backend: "openai".to_string(),
            base_url: None,
            model: DEFAULT_MODEL.to_string(),
            prompt: DEFAULT_PROMPT.to_string(),
            system: Some("You are a concise assistant. Reply in the user's language.".to_string()),
            max_tokens: 256,
            temperature: None,
            show_reasoning: false,
            tool_demo: false,
        };

        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--backend" => parsed.backend = take(&mut args, "--backend")?,
                "--base-url" => parsed.base_url = Some(take(&mut args, "--base-url")?),
                "--model" => parsed.model = take(&mut args, "--model")?,
                "--prompt" => parsed.prompt = take(&mut args, "--prompt")?,
                "--system" => parsed.system = Some(take(&mut args, "--system")?),
                "--no-system" => parsed.system = None,
                "--max-tokens" => {
                    parsed.max_tokens = take(&mut args, "--max-tokens")?.parse()?;
                }
                "--temperature" => {
                    parsed.temperature = Some(take(&mut args, "--temperature")?.parse()?);
                }
                "--show-reasoning" => parsed.show_reasoning = true,
                "--tool-demo" => parsed.tool_demo = true,
                "--help" | "-h" => {
                    print_help();
                    std::process::exit(0);
                }
                other => return Err(format!("unknown argument: {other}").into()),
            }
        }
        Ok(parsed)
    }

    fn protocol(&self) -> Result<ModelProtocol, Box<dyn std::error::Error>> {
        match self.backend.as_str() {
            "openai" | "chat" | "chat_completions" => Ok(ModelProtocol::ChatCompletions),
            "anthropic" | "messages" => Ok(ModelProtocol::Messages),
            "responses" => Ok(ModelProtocol::Responses),
            other => Err(format!("unknown backend: {other}").into()),
        }
    }
}

fn take(
    args: &mut impl Iterator<Item = String>,
    flag: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    args.next()
        .ok_or_else(|| format!("{flag} requires a value").into())
}

fn print_help() {
    println!(
        "protocol probe\n\
         \n\
         --backend <openai|anthropic|responses>  default: openai\n\
         --base-url <url>                        override provider base URL\n\
         --model <name>                          default: {DEFAULT_MODEL}\n\
         --prompt <text>                         default: {DEFAULT_PROMPT}\n\
         --system <text>                         system prompt\n\
         --no-system                             omit system prompt\n\
         --max-tokens <n>                        default: 256\n\
         --temperature <f>                       optional\n\
         --show-reasoning                        print reasoning deltas to stderr\n\
         --tool-demo                             add get_weather tool and test tool calls"
    );
}
