//! 模型请求：规范会话 + 工具 + 采样参数 + 能力提示。
//! 不包含 provider 请求体；adapter 负责映射。
//! 所有可选字段用 Option 表达“未设置”，不要用默认值覆盖 provider 默认。

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::conversation::ModelItem;

/// 模型请求。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ModelRequest {
    pub items: Vec<ModelItem>,
    pub tools: Vec<ToolDefinition>,
    pub tool_choice: Option<ToolChoice>,
    pub params: SamplingParams,
    pub length_policy: LengthPolicy,
    pub response_format: Option<ResponseFormat>,
    pub hosted_tools: Vec<HostedTool>,
    pub cache: CacheHints,
    pub metadata: RequestMetadata,
}

/// 采样参数。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SamplingParams {
    pub max_tokens: Option<u32>,
    pub temperature: Option<f32>,
    pub top_p: Option<f32>,
    pub stop: Vec<String>,
    pub reasoning_effort: Option<ReasoningEffort>,
}

/// 推理强度。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReasoningEffort {
    Minimal,
    Low,
    Medium,
    High,
}

/// 长度截断策略。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LengthPolicy {
    Fail,
    #[default]
    CompleteToolCalls,
    CompletePartial,
}

/// 工具定义。覆盖 codex ToolSpec 的主要形态。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToolDefinition {
    Function {
        name: String,
        description: Option<String>,
        parameters: Value,
    },
    Freeform {
        name: String,
        description: Option<String>,
        format: String,
    },
    Namespace {
        name: String,
        description: Option<String>,
        tools: Vec<ToolDefinition>,
    },
}

/// 工具选择。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToolChoice {
    Auto,
    None,
    Required,
    Function { name: String },
}

/// provider 托管工具。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HostedTool {
    WebSearch { filters: Option<Value> },
    XSearch,
    CodeInterpreter,
    ToolSearch,
}

/// 结构化输出。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ResponseFormat {
    JsonSchema {
        name: String,
        schema: Value,
        strict: bool,
    },
}

/// 缓存提示。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CacheHints {
    pub prompt_cache_key: Option<String>,
    pub breakpoints: Vec<u32>,
}

/// 请求元数据；不包含密钥。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestMetadata {
    pub trace_id: Option<String>,
    pub conversation_id: Option<String>,
    pub request_id: Option<String>,
    pub deadline: Option<Duration>,
}

#[cfg(test)]
#[path = "request_test.rs"]
mod tests;
