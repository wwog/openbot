//! 模型请求与流事件的中立表示。
//! 这里不依赖任何 provider SDK；适配器负责把 provider 事件映射到 ModelEvent。
//! 字段刻意保留 raw/opaque 位置，避免多协议信息在归一化时丢失。

use std::fmt;

use serde_json::Value;

/// 模型 API 的线协议形态。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelProtocol {
    /// OpenAI Chat Completions (`/chat/completions`)。
    ChatCompletions,
    /// OpenAI Responses (`/responses`)。
    Responses,
    /// Anthropic Messages (`/messages`)。
    Messages,
}

impl ModelProtocol {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ChatCompletions => "chat_completions",
            Self::Responses => "responses",
            Self::Messages => "messages",
        }
    }
}

/// 对话角色。System 在 Anthropic 协议里是顶层字段，不是 messages 的一项。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatRole {
    System,
    User,
    Assistant,
    Tool,
}

impl ChatRole {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::User => "user",
            Self::Assistant => "assistant",
            Self::Tool => "tool",
        }
    }
}

/// 一条中性消息。
///
/// Assistant 可以携带 tool_calls；Tool 消息用 tool_call_id 关联结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatMessage {
    pub role: ChatRole,
    pub content: String,
    pub tool_calls: Vec<ModelToolCall>,
    pub tool_call_id: Option<String>,
}

impl ChatMessage {
    #[must_use]
    pub fn new(role: ChatRole, content: impl Into<String>) -> Self {
        Self {
            role,
            content: content.into(),
            tool_calls: Vec::new(),
            tool_call_id: None,
        }
    }

    #[must_use]
    pub fn assistant_with_tools(
        content: impl Into<String>,
        tool_calls: Vec<ModelToolCall>,
    ) -> Self {
        Self {
            role: ChatRole::Assistant,
            content: content.into(),
            tool_calls,
            tool_call_id: None,
        }
    }

    #[must_use]
    pub fn tool_result(tool_call_id: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            role: ChatRole::Tool,
            content: content.into(),
            tool_calls: Vec::new(),
            tool_call_id: Some(tool_call_id.into()),
        }
    }
}

/// 模型连接配置。
///
/// `Debug` 会隐藏 `api_key`；不要把密钥写进日志、事件或错误信息。
#[derive(Clone, PartialEq)]
pub struct ModelConfig {
    pub protocol: ModelProtocol,
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    pub max_tokens: Option<u32>,
    pub temperature: Option<f32>,
    pub context_window: u64,
    pub extra_headers: Vec<(String, String)>,
    pub force_http1: bool,
}

impl ModelConfig {
    #[must_use]
    pub fn new(
        protocol: ModelProtocol,
        base_url: impl Into<String>,
        api_key: impl Into<String>,
        model: impl Into<String>,
    ) -> Self {
        Self {
            protocol,
            base_url: base_url.into(),
            api_key: api_key.into(),
            model: model.into(),
            max_tokens: None,
            temperature: None,
            context_window: 1_000_000,
            extra_headers: Vec::new(),
            force_http1: false,
        }
    }
}

impl fmt::Debug for ModelConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ModelConfig")
            .field("protocol", &self.protocol)
            .field("base_url", &self.base_url)
            .field("api_key", &"<redacted>")
            .field("model", &self.model)
            .field("max_tokens", &self.max_tokens)
            .field("temperature", &self.temperature)
            .field("context_window", &self.context_window)
            .field("extra_headers", &self.extra_headers)
            .field("force_http1", &self.force_http1)
            .finish()
    }
}

/// 工具定义。`parameters` 使用 JSON Schema；schema 文本来自 codex-rs 对齐层。
#[derive(Clone, Debug, PartialEq)]
pub struct ToolDefinition {
    pub name: String,
    pub description: Option<String>,
    pub parameters: Value,
}

impl ToolDefinition {
    #[must_use]
    pub fn new(name: impl Into<String>, parameters: Value) -> Self {
        Self {
            name: name.into(),
            description: None,
            parameters,
        }
    }
}

/// 工具选择策略。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolChoice {
    Auto,
    None,
    Required,
    Function(String),
}

/// 模型要求执行的一次工具调用。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelToolCall {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

/// 一次模型请求。system 单独存放，适配器按协议决定放在顶层还是 items 里。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelRequest {
    pub system: Option<String>,
    pub messages: Vec<ChatMessage>,
    pub tools: Vec<ToolDefinition>,
    pub tool_choice: Option<ToolChoice>,
    pub max_tokens: Option<u32>,
    pub temperature: Option<f32>,
}

/// 归一化后的 token 用量。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelUsage {
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub total_tokens: u32,
    pub reasoning_tokens: u32,
    pub cached_prompt_tokens: u32,
}

/// 模型流事件。适配器只发这些事件，不泄漏 provider 类型。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelEvent {
    Started,
    FirstToken,
    TextDelta(String),
    ReasoningDelta(String),
    ReasoningCompleted {
        signature: String,
    },
    ToolCallDelta {
        tool_index: u32,
        id: Option<String>,
        name: Option<String>,
        arguments_delta: Option<String>,
    },
    Retrying {
        attempt: u32,
        max_retries: u32,
        reason: String,
    },
    Completed {
        text: String,
        tool_calls: Vec<ModelToolCall>,
        usage: Option<ModelUsage>,
        stop_reason: Option<String>,
    },
    Failed {
        message: String,
        retryable: bool,
        status_code: Option<u16>,
    },
}

#[cfg(test)]
#[path = "types_test.rs"]
mod tests;
