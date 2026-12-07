//! MCP 客户端：initialize 握手、分页与能力检查。
//! 负责 MCP 方法语义与协议版本/能力门禁；JSON-RPC 关联在 rpc.rs。
//! 所有等待都有超时或取消终止条件；版本/能力缺失返回结构化错误。

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use crate::error::McpError;
use crate::protocol::{
    CallToolParams, Implementation, InitializeParams, InitializeResult, ListToolsResult,
    MCP_PROTOCOL_VERSION, MCP_SUPPORTED_PROTOCOL_VERSIONS, McpCallToolResult, McpTool,
};
use crate::rpc::RpcClient;
use crate::transport::McpTransport;

/// 单次请求默认超时；慢 MCP 工具应由上层配置更长的工具超时。
pub const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// 分页上限，保证 list_tools 一定有终止条件。
pub const MAX_TOOL_LIST_PAGES: usize = 64;
/// 工具数量上限，防止恶意 server 无限分页。
pub const MAX_TOOLS: usize = 4096;

/// 客户端配置。
#[derive(Clone, Debug)]
pub struct McpClientConfig {
    pub client_info: Implementation,
    pub request_timeout: Duration,
}

impl Default for McpClientConfig {
    fn default() -> Self {
        Self {
            client_info: Implementation {
                name: "openbot".to_owned(),
                version: env!("CARGO_PKG_VERSION").to_owned(),
            },
            request_timeout: DEFAULT_REQUEST_TIMEOUT,
        }
    }
}

/// 服务端通知；无法处理的通知也要交给上层，而不是丢弃。
#[derive(Clone, Debug, PartialEq)]
pub struct McpNotification {
    pub method: String,
    pub params: Option<Value>,
}

/// MCP 客户端；共享给 catalog 与工具适配器。
pub struct McpClient {
    rpc: Arc<RpcClient>,
    server: Arc<InitializeResult>,
}

impl McpClient {
    /// 建立连接并完成初始化；失败时关闭传输，避免留下子进程。
    pub async fn connect(
        transport: Arc<dyn McpTransport>,
        config: McpClientConfig,
    ) -> Result<Self, McpError> {
        if config.request_timeout.is_zero() {
            return Err(McpError::InvalidArguments {
                message: "request_timeout must be greater than zero".to_owned(),
            });
        }
        let rpc = RpcClient::start(transport, config.request_timeout);
        match handshake(&rpc, &config).await {
            Ok(server) => Ok(Self {
                rpc,
                server: Arc::new(server),
            }),
            Err(error) => {
                let _ = rpc.close().await;
                Err(error)
            }
        }
    }

    /// initialize 结果：协议版本、能力、serverInfo、instructions。
    #[must_use]
    pub fn server(&self) -> &InitializeResult {
        &self.server
    }

    #[must_use]
    pub fn server_info(&self) -> &Implementation {
        &self.server.server_info
    }

    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<McpNotification> {
        self.rpc.subscribe()
    }

    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.rpc.is_closed()
    }

    /// 拉取全部工具；服务端未声明 tools 能力时返回 UnsupportedCapability。
    pub async fn list_tools(&self) -> Result<Vec<McpTool>, McpError> {
        self.ensure_tools_capability()?;
        let mut tools = Vec::new();
        let mut cursor: Option<String> = None;
        let mut seen_cursors = HashSet::new();

        for _ in 0..MAX_TOOL_LIST_PAGES {
            let params = match &cursor {
                Some(cursor) => json!({ "cursor": cursor }),
                None => json!({}),
            };
            let value = self.rpc.request("tools/list", params, None).await?;
            let page: ListToolsResult =
                serde_json::from_value(value).map_err(|error| McpError::Protocol {
                    message: format!("invalid tools/list result: {error}"),
                })?;
            tools.extend(page.tools);
            if tools.len() > MAX_TOOLS {
                return Err(McpError::Protocol {
                    message: format!("tools/list returned more than {MAX_TOOLS} tools"),
                });
            }
            match page.next_cursor {
                Some(next) if !next.is_empty() => {
                    if !seen_cursors.insert(next.clone()) {
                        return Err(McpError::Protocol {
                            message: format!("tools/list repeated cursor `{next}`"),
                        });
                    }
                    cursor = Some(next);
                }
                _ => return Ok(tools),
            }
        }

        Err(McpError::Protocol {
            message: format!("tools/list exceeded {MAX_TOOL_LIST_PAGES} pages"),
        })
    }

    /// 调用工具；`arguments` 必须是 JSON object。
    pub async fn call_tool(
        &self,
        name: &str,
        arguments: Value,
    ) -> Result<McpCallToolResult, McpError> {
        self.call_tool_with_cancel(name, arguments, None).await
    }

    /// 可取消的工具调用；取消时清理 pending 并向 server 发送 cancelled 通知。
    pub async fn call_tool_with_cancel(
        &self,
        name: &str,
        arguments: Value,
        cancel: Option<&CancellationToken>,
    ) -> Result<McpCallToolResult, McpError> {
        self.ensure_tools_capability()?;
        if name.trim().is_empty() {
            return Err(McpError::InvalidToolName {
                name: name.to_owned(),
            });
        }
        if !arguments.is_object() {
            return Err(McpError::InvalidArguments {
                message: "tool arguments must be a JSON object".to_owned(),
            });
        }
        let params = serde_json::to_value(CallToolParams {
            name: name.to_owned(),
            arguments: Some(arguments),
        })
        .map_err(|error| McpError::InvalidArguments {
            message: error.to_string(),
        })?;
        let value = self.rpc.request("tools/call", params, cancel).await?;
        McpCallToolResult::from_value(value).map_err(|message| McpError::Protocol {
            message: format!("invalid tools/call result: {message}"),
        })
    }

    /// 关闭传输并中止 reader；重复调用安全。
    pub async fn shutdown(&self) -> Result<(), McpError> {
        self.rpc.close().await
    }

    fn ensure_tools_capability(&self) -> Result<(), McpError> {
        if self.server.supports_tools() {
            return Ok(());
        }
        Err(McpError::UnsupportedCapability {
            capability: "tools".to_owned(),
        })
    }
}

impl Drop for McpClient {
    fn drop(&mut self) {
        // reader task 持有 Arc<RpcClient>，不 abort 会形成引用循环并留下子进程。
        // Drop 不能 await：stdio 子进程由 StdioTransport 的 kill_on_drop 收尾。
        self.rpc.abort_reader();
    }
}

async fn handshake(
    rpc: &Arc<RpcClient>,
    config: &McpClientConfig,
) -> Result<InitializeResult, McpError> {
    let params = serde_json::to_value(InitializeParams {
        protocol_version: MCP_PROTOCOL_VERSION.to_owned(),
        capabilities: crate::protocol::ClientCapabilities {},
        client_info: config.client_info.clone(),
    })
    .map_err(|error| McpError::Protocol {
        message: format!("failed to encode initialize params: {error}"),
    })?;
    let value = rpc.request("initialize", params, None).await?;
    let result: InitializeResult =
        serde_json::from_value(value).map_err(|error| McpError::Protocol {
            message: format!("invalid initialize result: {error}"),
        })?;
    if !MCP_SUPPORTED_PROTOCOL_VERSIONS.contains(&result.protocol_version.as_str()) {
        return Err(McpError::UnsupportedProtocolVersion {
            version: result.protocol_version,
        });
    }
    rpc.notify("notifications/initialized", Value::Null).await?;
    Ok(result)
}

#[cfg(test)]
#[path = "client_test.rs"]
mod tests;
