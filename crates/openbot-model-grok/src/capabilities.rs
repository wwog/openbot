//! 由 ModelConfig 推导 adapter 能力。
//! 能力按 protocol + model 变化；只声明本 adapter 真能映射的能力，
//! 线协议支持但 conversation 层表达不了的（freeform/namespace/hosted 子类）一律 false。
//! 不发起网络请求。

use openbot_model::{
    HostedToolMask, ModelCapabilities, ModelConfig, ModelProtocol, PromptCacheSupport,
    ReasoningSupport, StructuredOutputSupport, ToolChoiceModes,
};

pub(crate) const ADAPTER_VERSION: &str = "openbot-model-grok/0.1";

pub(crate) fn capabilities(config: &ModelConfig) -> ModelCapabilities {
    let mut caps = ModelCapabilities {
        protocol: config.protocol,
        model: config.model.clone(),
        streaming: true,
        tool_calls: true,
        streaming_tool_calls: true,
        parallel_tool_calls: true,
        tool_choice_modes: ToolChoiceModes {
            auto: true,
            none: true,
            required: true,
            named: true,
        },
        freeform_tools: false,
        tool_namespaces: false,
        tool_search: false,
        reasoning: ReasoningSupport::default(),
        images: true,
        hosted_tools: HostedToolMask::default(),
        structured_output: StructuredOutputSupport::default(),
        prompt_cache: PromptCacheSupport::default(),
        multiple_system: true,
        max_context_tokens: config.context_window,
        max_output_tokens: config.max_tokens.unwrap_or(128_000),
    };

    match config.protocol {
        ModelProtocol::ChatCompletions => {
            caps.structured_output.native = true;
            caps.prompt_cache.automatic = true;
        }
        ModelProtocol::Responses => {
            caps.reasoning = ReasoningSupport {
                summary: true,
                signature: false,
                encrypted: true,
                replay_required: true,
            };
            // 只声明 ConversationRequest 真能表达的 hosted tool；CodeInterpreter /
            // ToolSearch 在 grok 的 conversation 层没有映射，声明为 true 会误导上游。
            caps.hosted_tools = HostedToolMask {
                web_search: true,
                x_search: true,
                ..HostedToolMask::default()
            };
            caps.structured_output.native = true;
            caps.prompt_cache.key = true;
        }
        ModelProtocol::Messages => {
            caps.reasoning = ReasoningSupport {
                summary: false,
                signature: true,
                encrypted: true,
                replay_required: true,
            };
            caps.structured_output.via_tool = true;
            caps.prompt_cache.breakpoints = true;
        }
    }

    caps
}

#[cfg(test)]
#[path = "capabilities_test.rs"]
mod tests;
