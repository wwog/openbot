//! Adapter 能力声明：调用方在发请求前做 preflight。
//! 能力按 model 变化，不只按 protocol；不支持的能力必须显式拒绝或降级。
//! 声明与实际映射必须由 contract tests 对齐。

use crate::request::ToolChoice;
use crate::types::ModelProtocol;

/// 工具选择模式支持。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ToolChoiceModes {
    pub auto: bool,
    pub none: bool,
    pub required: bool,
    pub named: bool,
}

impl ToolChoiceModes {
    #[must_use]
    pub fn supports(&self, choice: &ToolChoice) -> bool {
        match choice {
            ToolChoice::Auto => self.auto,
            ToolChoice::None => self.none,
            ToolChoice::Required => self.required,
            ToolChoice::Function { .. } => self.named,
        }
    }
}

/// 推理/thinking 支持。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReasoningSupport {
    pub summary: bool,
    pub signature: bool,
    pub encrypted: bool,
    pub replay_required: bool,
}

/// hosted tool 支持。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HostedToolMask {
    pub web_search: bool,
    pub x_search: bool,
    pub code_interpreter: bool,
    pub tool_search: bool,
}

/// 结构化输出支持。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StructuredOutputSupport {
    pub native: bool,
    pub via_tool: bool,
}

/// prompt cache 支持。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PromptCacheSupport {
    pub automatic: bool,
    pub key: bool,
    pub breakpoints: bool,
}

/// 一个 model 端点的能力声明。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelCapabilities {
    pub protocol: ModelProtocol,
    pub model: String,
    pub streaming: bool,
    pub tool_calls: bool,
    pub streaming_tool_calls: bool,
    pub parallel_tool_calls: bool,
    pub tool_choice_modes: ToolChoiceModes,
    pub freeform_tools: bool,
    pub tool_namespaces: bool,
    pub tool_search: bool,
    pub reasoning: ReasoningSupport,
    pub images: bool,
    pub hosted_tools: HostedToolMask,
    pub structured_output: StructuredOutputSupport,
    pub prompt_cache: PromptCacheSupport,
    pub multiple_system: bool,
    pub max_context_tokens: u64,
    pub max_output_tokens: u32,
}

#[cfg(test)]
#[path = "capabilities_test.rs"]
mod tests;
