//! MCP 错误分类：能力缺失、协议违规、传输故障必须可区分。
//! 负责给出稳定的 `kind` 与「是否可重试」判断；不负责 UI 文案。
//! 上层按变体决定降级：Unavailable 类不中断 turn，其余作为工具错误回给模型。

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 结构化 MCP 错误；wire 形态带 `kind` 标签，便于 gateway/A2A 映射。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, thiserror::Error)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum McpError {
    #[error("mcp transport error: {message}")]
    Transport { message: String },
    #[error("mcp transport closed")]
    TransportClosed,
    #[error("mcp request `{method}` timed out")]
    Timeout { method: String },
    #[error("mcp request `{method}` was cancelled")]
    Cancelled { method: String },
    #[error("mcp server error {code}: {message}")]
    Server {
        code: i64,
        message: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        data: Option<Value>,
    },
    #[error("mcp protocol violation: {message}")]
    Protocol { message: String },
    #[error("mcp server does not support capability `{capability}`")]
    UnsupportedCapability { capability: String },
    #[error("mcp server protocol version `{version}` is not supported")]
    UnsupportedProtocolVersion { version: String },
    #[error("invalid mcp tool name: {name}")]
    InvalidToolName { name: String },
    #[error("invalid mcp tool arguments: {message}")]
    InvalidArguments { message: String },
    #[error("mcp client is closed")]
    Closed,
}

impl McpError {
    /// 稳定分类，供事件/日志/HTTP 错误映射使用；不要依赖 Display 文案。
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Transport { .. } => "transport",
            Self::TransportClosed => "transport_closed",
            Self::Timeout { .. } => "timeout",
            Self::Cancelled { .. } => "cancelled",
            Self::Server { .. } => "server",
            Self::Protocol { .. } => "protocol",
            Self::UnsupportedCapability { .. } => "unsupported_capability",
            Self::UnsupportedProtocolVersion { .. } => "unsupported_protocol_version",
            Self::InvalidToolName { .. } => "invalid_tool_name",
            Self::InvalidArguments { .. } => "invalid_arguments",
            Self::Closed => "closed",
        }
    }

    /// 传输/生命周期类故障：工具调用应降级为 `ToolUnavailable`，而不是内部错误。
    #[must_use]
    pub fn is_unavailable(&self) -> bool {
        matches!(
            self,
            Self::Transport { .. }
                | Self::TransportClosed
                | Self::Timeout { .. }
                | Self::Cancelled { .. }
                | Self::UnsupportedCapability { .. }
                | Self::UnsupportedProtocolVersion { .. }
                | Self::Closed
        )
    }
}

#[cfg(test)]
#[path = "error_test.rs"]
mod tests;
