//! 协议层的连接配置与协议枚举。
//! 不包含会话内容、流事件或 provider 客户端；这些在 conversation/request/response/event。
//! ModelConfig 的 Debug 必须隐藏 api_key。

use serde::{Deserialize, Serialize};
use std::fmt;
use std::time::Duration;

/// 模型 API 的线协议形态。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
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
    pub idle_timeout: Duration,
    pub total_timeout: Duration,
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
            idle_timeout: Duration::from_secs(60),
            total_timeout: Duration::from_secs(1800),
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
            .field("idle_timeout", &self.idle_timeout)
            .field("total_timeout", &self.total_timeout)
            .finish()
    }
}

#[cfg(test)]
#[path = "types_test.rs"]
mod tests;
