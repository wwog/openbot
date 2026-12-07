//! 规范会话模型：输入/输出的有序 item 列表。
//! 对齐 grok 的 ConversationItem 语义，但只暴露 provider 中立类型。
//! ProviderState 原样保存无法中立表达的字段，跨协议/模型时不得复用。

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::types::ModelProtocol;

/// 会话中的一项。顺序就是 provider 看到的顺序。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ModelItem {
    System {
        text: String,
    },
    User {
        parts: Vec<ContentPart>,
    },
    Assistant {
        content: String,
        tool_calls: Vec<ModelToolCall>,
        provider_state: Option<ProviderState>,
    },
    ToolResult {
        tool_call_id: String,
        parts: Vec<ContentPart>,
        is_error: bool,
    },
    Reasoning {
        text: String,
        signature: Option<String>,
        provider_state: Option<ProviderState>,
    },
    BackendToolCall {
        provider_state: ProviderState,
    },
}

impl ModelItem {
    #[must_use]
    pub fn system(text: impl Into<String>) -> Self {
        Self::System { text: text.into() }
    }

    #[must_use]
    pub fn user(text: impl Into<String>) -> Self {
        Self::User {
            parts: vec![ContentPart::Text(text.into())],
        }
    }

    #[must_use]
    pub fn assistant(content: impl Into<String>, tool_calls: Vec<ModelToolCall>) -> Self {
        Self::Assistant {
            content: content.into(),
            tool_calls,
            provider_state: None,
        }
    }

    #[must_use]
    pub fn tool_result(tool_call_id: impl Into<String>, text: impl Into<String>) -> Self {
        Self::ToolResult {
            tool_call_id: tool_call_id.into(),
            parts: vec![ContentPart::Text(text.into())],
            is_error: false,
        }
    }
}

/// 消息内容块。
///
/// 使用 adjacent tagging（`type` + `content`）：`Text(String)` 是 newtype variant，
/// internally tagged 会把 `{"type":"text","content":"..."}` 写成无法反序列化的形式。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "content", rename_all = "snake_case")]
pub enum ContentPart {
    Text(String),
    Image(ImageContent),
}

/// 图片内容；`source` 决定 URL 还是 base64。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageContent {
    pub media_type: String,
    pub source: ImageSource,
}

/// 图片来源；newtype variant 同样必须用 adjacent tagging。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "content", rename_all = "snake_case")]
pub enum ImageSource {
    Url(String),
    Base64(String),
}

/// 模型要求执行的一次工具调用。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelToolCall {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

/// 无法中立表达的 provider 原始状态。
///
/// `payload` 只允许由同 protocol + model + adapter schema 的 adapter 解释；
/// 其他 adapter 只能丢弃或显式转换，不能猜测。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProviderState {
    pub protocol: ModelProtocol,
    pub model: String,
    pub adapter_version: String,
    pub kind: String,
    pub schema: u16,
    pub payload: Value,
}

impl ProviderState {
    #[must_use]
    pub fn new(
        protocol: ModelProtocol,
        model: impl Into<String>,
        adapter_version: impl Into<String>,
        kind: impl Into<String>,
        payload: Value,
    ) -> Self {
        Self {
            protocol,
            model: model.into(),
            adapter_version: adapter_version.into(),
            kind: kind.into(),
            schema: 1,
            payload,
        }
    }
}

#[cfg(test)]
#[path = "conversation_test.rs"]
mod tests;
