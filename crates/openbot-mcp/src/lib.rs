//! openbot-mcp：MCP stdio 客户端、工具目录与显式降级。
//! 协议/传输由官方 rmcp 实现；本 crate 只负责 OpenBot 的名称映射、内容适配与错误降级。
//! 不负责 server 配置发现、审批和 UI 呈现（上层负责）。
//! 能力缺失必须返回结构化 `McpError`，不允许静默返回空目录。

pub mod catalog;
pub mod client;
pub mod error;
pub mod transport;

pub use catalog::{MCP_TOOL_PREFIX, McpCatalogIssue, McpToolCatalog, McpToolEntry};
pub use client::{McpClient, McpClientConfig, McpNotification};
pub use error::McpError;
pub use rmcp::model::{
    CallToolResult as McpCallToolResult, Implementation, InitializeResult, Tool as McpTool,
};
pub use transport::{McpServerCommand, McpTransportError, StdioTransport};

#[cfg(test)]
mod test_support;
