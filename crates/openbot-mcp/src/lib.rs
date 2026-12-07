//! openbot-mcp：MCP stdio 客户端、工具目录与显式降级。
//! 负责 initialize / tools.list / tools.call、名称映射与内容块转换；
//! 不负责 server 配置发现、审批和 UI 呈现（上层负责）。
//! 能力缺失必须返回结构化 `McpError`，不允许静默返回空目录。

pub mod catalog;
pub mod client;
pub mod error;
pub mod protocol;
mod rpc;
pub mod transport;

pub use catalog::{MCP_TOOL_PREFIX, McpCatalogIssue, McpToolCatalog, McpToolEntry};
pub use client::{McpClient, McpClientConfig, McpNotification};
pub use error::McpError;
pub use protocol::{
    Implementation, InitializeResult, McpCallToolResult, McpContent, McpTool, RequestId,
    ServerCapabilities,
};
pub use transport::{McpServerCommand, McpTransport, McpTransportError, StdioTransport};

#[cfg(test)]
mod test_support;
