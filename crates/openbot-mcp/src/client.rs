//! MCP 客户端：连接、initialize 结果、工具目录与调用。
//! JSON-RPC 关联、超时、取消通知、协议版本协商全部交给 rmcp；这里只保留门禁与错误分类。
//! 所有等待都有超时或取消终止条件；版本/能力缺失返回结构化错误。

use std::sync::Arc;
use std::time::Duration;

use rmcp::ClientHandler;
#[allow(deprecated)]
use rmcp::model::{
    CallToolRequestParams, CallToolResult, CancelledNotificationParam, ClientCapabilities,
    ClientConfig, CustomNotification, Implementation, InitializeResult,
    LoggingMessageNotificationParam, ProgressNotificationParam, ProtocolVersion,
    ResourceUpdatedNotificationParam, Tool,
};
use rmcp::service::{
    ClientLifecycleMode, ClientServiceExt, NotificationContext, RoleClient, RunningService,
    ServiceError,
};
use rmcp::transport::Transport;
use serde_json::Value;
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use crate::error::McpError;
use crate::transport::McpTransportError;

/// 单次请求默认超时；慢 MCP 工具应由上层配置更长的工具超时。
pub const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// 分页上限，保证 list_tools 一定有终止条件。
pub const MAX_TOOL_LIST_PAGES: usize = 64;
/// 工具数量上限，防止恶意 server 无限分页。
pub const MAX_TOOLS: usize = 4096;
/// 客户端首选协议版本；与 codex 的 legacy stdio 行为一致。
pub const MCP_PROTOCOL_VERSION: ProtocolVersion = ProtocolVersion::V_2025_06_18;
/// 可接受的服务端协议版本；rmcp 已知的版本才放行，未知版本显式失败。
pub const MCP_SUPPORTED_PROTOCOL_VERSIONS: &[&str] = &[
    "2026-07-28",
    "2025-11-25",
    "2025-06-18",
    "2025-03-26",
    "2024-11-05",
];

/// 客户端配置。
#[derive(Clone, Debug)]
pub struct McpClientConfig {
    pub client_info: Implementation,
    pub request_timeout: Duration,
}

impl Default for McpClientConfig {
    fn default() -> Self {
        Self {
            client_info: Implementation::new("openbot", env!("CARGO_PKG_VERSION")),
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
    service: RunningService<RoleClient, NotificationHandler>,
    server: Arc<InitializeResult>,
    notifications: broadcast::Sender<McpNotification>,
    request_timeout: Duration,
}

impl McpClient {
    /// 建立连接并完成初始化；失败时关闭传输，避免留下子进程。
    pub async fn connect<T, E>(transport: T, config: McpClientConfig) -> Result<Self, McpError>
    where
        T: Transport<RoleClient, Error = E> + Send + 'static,
        E: std::error::Error + Send + Sync + 'static,
    {
        if config.request_timeout.is_zero() {
            return Err(McpError::InvalidArguments {
                message: "request_timeout must be greater than zero".to_owned(),
            });
        }
        let (notifications, _) = broadcast::channel(64);
        let handler = NotificationHandler {
            notifications: notifications.clone(),
            info: ClientConfig::new(ClientCapabilities::default(), config.client_info)
                .with_protocol_version(MCP_PROTOCOL_VERSION),
        };
        let service = tokio::time::timeout(
            config.request_timeout,
            handler.serve_with_lifecycle(transport, ClientLifecycleMode::Initialize),
        )
        .await
        .map_err(|_| McpError::Timeout {
            method: "initialize".to_owned(),
        })?
        .map_err(initialize_error)?;

        let peer = service.peer_info().ok_or_else(|| McpError::Protocol {
            message: "initialize returned no server info".to_owned(),
        })?;
        if !MCP_SUPPORTED_PROTOCOL_VERSIONS.contains(&peer.protocol_version.to_string().as_str()) {
            let version = peer.protocol_version.to_string();
            service.cancellation_token().cancel();
            return Err(McpError::UnsupportedProtocolVersion { version });
        }
        let mut server = InitializeResult::new(peer.capabilities.clone());
        server.protocol_version = peer.protocol_version.clone();
        server.server_info = peer
            .server_info
            .clone()
            .unwrap_or_else(|| Implementation::new("unknown", "unknown"));
        server.instructions = peer.instructions.clone();
        server.meta = peer.meta.clone();
        Ok(Self {
            service,
            server: Arc::new(server),
            notifications,
            request_timeout: config.request_timeout,
        })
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
        self.notifications.subscribe()
    }

    /// 连接是否已关闭；transport EOF 后 service 循环会关闭 peer 通道。
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.service.is_closed() || self.service.peer().is_transport_closed()
    }

    /// 拉取全部工具；服务端未声明 tools 能力时返回 UnsupportedCapability。
    /// rmcp 负责 cursor 跟随与重复 cursor 终止，页数上限仍由 OpenBot 指定。
    pub async fn list_tools(&self) -> Result<Vec<Tool>, McpError> {
        self.ensure_tools_capability()?;
        let page = tokio::time::timeout(
            self.request_timeout,
            self.service
                .peer()
                .list_all_tools_with_max_pages(MAX_TOOL_LIST_PAGES),
        )
        .await
        .map_err(|_| McpError::Timeout {
            method: "tools/list".to_owned(),
        })?
        .map_err(|error| service_error(error, "tools/list"))?;
        if page.items.len() > MAX_TOOLS {
            return Err(McpError::Protocol {
                message: format!("tools/list returned more than {MAX_TOOLS} tools"),
            });
        }
        Ok(page.items)
    }

    /// 调用工具；`arguments` 必须是 JSON object。
    pub async fn call_tool(
        &self,
        name: &str,
        arguments: Value,
    ) -> Result<CallToolResult, McpError> {
        self.call_tool_with_cancel(name, arguments, None).await
    }

    /// 可取消的工具调用；future 被 drop 时 rmcp 会发送 `notifications/cancelled`。
    pub async fn call_tool_with_cancel(
        &self,
        name: &str,
        arguments: Value,
        cancel: Option<&CancellationToken>,
    ) -> Result<CallToolResult, McpError> {
        self.ensure_tools_capability()?;
        if name.trim().is_empty() {
            return Err(McpError::InvalidToolName {
                name: name.to_owned(),
            });
        }
        let Value::Object(arguments) = arguments else {
            return Err(McpError::InvalidArguments {
                message: "tool arguments must be a JSON object".to_owned(),
            });
        };
        let mut params = CallToolRequestParams::new(name.to_owned());
        params.arguments = Some(arguments);

        let call = self.service.peer().call_tool(params);
        let result = match cancel {
            Some(cancel) => {
                tokio::select! {
                    biased;
                    () = cancel.cancelled() => {
                        return Err(McpError::Cancelled {
                            method: "tools/call".to_owned(),
                        });
                    }
                    result = tokio::time::timeout(self.request_timeout, call) => result,
                }
            }
            None => tokio::time::timeout(self.request_timeout, call).await,
        };
        match result {
            Err(_) => Err(McpError::Timeout {
                method: "tools/call".to_owned(),
            }),
            Ok(Err(error)) => Err(service_error(error, "tools/call")),
            Ok(Ok(result)) => Ok(result),
        }
    }

    /// 关闭连接；重复调用安全。子进程由 rmcp transport 的 Drop 收尾。
    pub async fn shutdown(&self) -> Result<(), McpError> {
        self.service.cancellation_token().cancel();
        Ok(())
    }

    fn ensure_tools_capability(&self) -> Result<(), McpError> {
        if self.server.capabilities.tools.is_some() {
            return Ok(());
        }
        Err(McpError::UnsupportedCapability {
            capability: "tools".to_owned(),
        })
    }
}

impl Drop for McpClient {
    fn drop(&mut self) {
        // RunningService 自带 DropGuard；这里显式取消，保证 pid/子进程立即回收。
        self.service.cancellation_token().cancel();
    }
}

/// 把 rmcp 通知回调转成 OpenBot 的通用通知信封。
struct NotificationHandler {
    notifications: broadcast::Sender<McpNotification>,
    info: ClientConfig,
}

impl NotificationHandler {
    fn forward(&self, method: &str, params: Option<Value>) {
        let _ = self.notifications.send(McpNotification {
            method: method.to_owned(),
            params,
        });
    }

    fn forward_params<T>(&self, method: &str, params: T)
    where
        T: serde::Serialize,
    {
        self.forward(method, serde_json::to_value(params).ok());
    }
}

impl ClientHandler for NotificationHandler {
    fn get_info(&self) -> ClientConfig {
        self.info.clone()
    }

    async fn on_cancelled(
        &self,
        params: CancelledNotificationParam,
        _context: NotificationContext<RoleClient>,
    ) {
        self.forward_params("notifications/cancelled", params);
    }

    async fn on_progress(
        &self,
        params: ProgressNotificationParam,
        _context: NotificationContext<RoleClient>,
    ) {
        self.forward_params("notifications/progress", params);
    }

    #[allow(deprecated)]
    async fn on_logging_message(
        &self,
        params: LoggingMessageNotificationParam,
        _context: NotificationContext<RoleClient>,
    ) {
        self.forward_params("notifications/message", params);
    }

    async fn on_resource_updated(
        &self,
        params: ResourceUpdatedNotificationParam,
        _context: NotificationContext<RoleClient>,
    ) {
        self.forward_params("notifications/resources/updated", params);
    }

    async fn on_resource_list_changed(&self, _context: NotificationContext<RoleClient>) {
        self.forward("notifications/resources/list_changed", None);
    }

    async fn on_tool_list_changed(&self, _context: NotificationContext<RoleClient>) {
        self.forward("notifications/tools/list_changed", None);
    }

    async fn on_prompt_list_changed(&self, _context: NotificationContext<RoleClient>) {
        self.forward("notifications/prompts/list_changed", None);
    }

    async fn on_custom_notification(
        &self,
        notification: CustomNotification,
        _context: NotificationContext<RoleClient>,
    ) {
        self.forward(&notification.method, notification.params);
    }
}

/// rmcp 的 service 错误 → OpenBot 的稳定分类。
fn service_error(error: ServiceError, method: &str) -> McpError {
    match error {
        ServiceError::McpError(error) => McpError::Server {
            code: i64::from(error.code.0),
            message: error.message.into_owned(),
            data: error.data,
        },
        ServiceError::TransportSend(error) => McpError::Transport {
            message: error.to_string(),
        },
        ServiceError::TransportClosed => McpError::TransportClosed,
        ServiceError::UnexpectedResponse => McpError::Protocol {
            message: format!("unexpected response to `{method}`"),
        },
        ServiceError::SubscriptionLagged { capacity } => McpError::Protocol {
            message: format!("subscription lagged with capacity {capacity}"),
        },
        ServiceError::Cancelled { reason } => McpError::Cancelled {
            method: format!(
                "{method}{}",
                reason
                    .as_deref()
                    .map(|reason| format!(" ({reason})"))
                    .unwrap_or_default()
            ),
        },
        ServiceError::Timeout { timeout } => McpError::Timeout {
            method: format!("{method} ({timeout:?})"),
        },
        ServiceError::InputRequiredRoundsExceeded { max_rounds } => McpError::Protocol {
            message: format!("input_required exceeded {max_rounds} rounds"),
        },
        ServiceError::ListPaginationExceeded { max_pages } => McpError::Protocol {
            message: format!("tools/list exceeded {max_pages} pages"),
        },
        other => McpError::Protocol {
            message: other.to_string(),
        },
    }
}

/// 初始化失败没有 request id 语义，按连接/协议两类降级。
fn initialize_error(error: rmcp::service::ClientInitializeError) -> McpError {
    use rmcp::service::ClientInitializeError;
    match error {
        ClientInitializeError::ConnectionClosed(_message) => McpError::TransportClosed,
        ClientInitializeError::TransportError { error, context } => McpError::Transport {
            message: format!("{context}: {error}"),
        },
        ClientInitializeError::JsonRpcError(error) => McpError::Server {
            code: i64::from(error.code.0),
            message: error.message.into_owned(),
            data: error.data,
        },
        ClientInitializeError::NoCompatibleProtocolVersion { .. } => {
            McpError::UnsupportedProtocolVersion {
                version: "unknown".to_owned(),
            }
        }
        ClientInitializeError::Cancelled => McpError::Cancelled {
            method: "initialize".to_owned(),
        },
        other => McpError::Protocol {
            message: other.to_string(),
        },
    }
}

/// 启动/连接错误保留为 transport 分类，供 server 组合根降级报告。
impl From<McpTransportError> for McpError {
    fn from(error: McpTransportError) -> Self {
        Self::Transport {
            message: error.to_string(),
        }
    }
}

#[cfg(test)]
#[path = "client_test.rs"]
mod tests;
