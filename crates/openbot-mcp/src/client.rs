//! MCP 客户端：initialize 握手、请求关联、分页与能力检查。
//! 负责把响应/通知路由给调用方；不负责工具命名映射（catalog.rs）。
//! 所有等待都有超时或取消终止条件；版本/能力缺失返回结构化错误。

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::{broadcast, oneshot};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::error::McpError;
use crate::protocol::{
    CallToolParams, Implementation, IncomingMessage, InitializeParams, InitializeResult,
    ListToolsResult, MCP_PROTOCOL_VERSION, MCP_SUPPORTED_PROTOCOL_VERSIONS, McpCallToolResult,
    McpTool, request_message,
};
use crate::transport::{McpTransport, McpTransportError};

/// 单次请求默认超时；慢 MCP 工具应由上层配置更长的工具超时。
pub const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// 分页上限，保证 list_tools 一定有终止条件。
pub const MAX_TOOL_LIST_PAGES: usize = 64;
/// 工具数量上限，防止恶意 server 无限分页。
pub const MAX_TOOLS: usize = 4096;
/// 取消通知是 best-effort；超时后不能再次拖住调用方。
pub const CANCELLATION_NOTIFY_TIMEOUT: Duration = Duration::from_secs(1);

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
    inner: Arc<Inner>,
    server: Arc<InitializeResult>,
}

struct ClientState {
    closed: bool,
    pending: HashMap<u64, oneshot::Sender<Result<Value, McpError>>>,
}

struct Inner {
    transport: Arc<dyn McpTransport>,
    state: Mutex<ClientState>,
    next_id: AtomicU64,
    request_timeout: Duration,
    notifications: broadcast::Sender<McpNotification>,
    reader: Mutex<Option<JoinHandle<()>>>,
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
        let inner = Arc::new(Inner::new(transport, config.request_timeout));
        let reader = tokio::spawn({
            let inner = inner.clone();
            async move { inner.read_loop().await }
        });
        *inner.reader.lock().unwrap() = Some(reader);

        match handshake(&inner, &config).await {
            Ok(server) => Ok(Self {
                inner,
                server: Arc::new(server),
            }),
            Err(error) => {
                let _ = inner.close().await;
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
        self.inner.notifications.subscribe()
    }

    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.inner.state.lock().unwrap().closed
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
            let value = self.inner.request("tools/list", params, None).await?;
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
        let value = self.inner.request("tools/call", params, cancel).await?;
        McpCallToolResult::from_value(value).map_err(|message| McpError::Protocol {
            message: format!("invalid tools/call result: {message}"),
        })
    }

    /// 关闭传输并中止 reader；重复调用安全。
    pub async fn shutdown(&self) -> Result<(), McpError> {
        self.inner.close().await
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
        // reader task 持有 Arc<Inner>，不 abort 会形成引用循环并留下子进程。
        // Drop 不能 await：stdio 子进程由 StdioTransport 的 kill_on_drop 收尾。
        if let Some(handle) = self.inner.reader.lock().unwrap().take() {
            handle.abort();
        }
        self.inner.mark_closed(McpError::Closed);
    }
}

async fn handshake(
    inner: &Arc<Inner>,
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
    let value = inner.request("initialize", params, None).await?;
    let result: InitializeResult =
        serde_json::from_value(value).map_err(|error| McpError::Protocol {
            message: format!("invalid initialize result: {error}"),
        })?;
    if !MCP_SUPPORTED_PROTOCOL_VERSIONS.contains(&result.protocol_version.as_str()) {
        return Err(McpError::UnsupportedProtocolVersion {
            version: result.protocol_version,
        });
    }
    inner
        .notify("notifications/initialized", Value::Null)
        .await?;
    Ok(result)
}

impl Inner {
    fn new(transport: Arc<dyn McpTransport>, request_timeout: Duration) -> Self {
        let (notifications, _) = broadcast::channel(64);
        Self {
            transport,
            state: Mutex::new(ClientState {
                closed: false,
                pending: HashMap::new(),
            }),
            next_id: AtomicU64::new(1),
            request_timeout,
            notifications,
            reader: Mutex::new(None),
        }
    }

    async fn request(
        self: &Arc<Self>,
        method: &str,
        params: Value,
        cancel: Option<&CancellationToken>,
    ) -> Result<Value, McpError> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (sender, receiver) = oneshot::channel();
        {
            let mut state = self.state.lock().unwrap();
            if state.closed {
                return Err(McpError::Closed);
            }
            state.pending.insert(id, sender);
        }
        // registry 取消工具时会 abort future；guard 保证 pending 不会泄漏到超时之后。
        let mut guard = PendingGuard::new(self.clone(), id);

        if let Err(error) = self
            .send_message(
                request_message(id, method, params),
                &format!("`{method}` request"),
            )
            .await
        {
            guard.disarm();
            self.take_pending(id);
            self.mark_closed(error.clone());
            let _ = tokio::time::timeout(self.request_timeout, self.transport.close()).await;
            return Err(error);
        }

        let cancellation = async {
            match cancel {
                Some(token) => token.cancelled().await,
                None => std::future::pending::<()>().await,
            }
        };
        let outcome = tokio::select! {
            result = receiver => match result {
                Ok(result) => result,
                Err(_) => Err(McpError::TransportClosed),
            },
            () = tokio::time::sleep(self.request_timeout) => Err(McpError::Timeout {
                method: method.to_owned(),
            }),
            () = cancellation => Err(McpError::Cancelled {
                method: method.to_owned(),
            }),
        };

        if let Err(error @ (McpError::Timeout { .. } | McpError::Cancelled { .. })) = &outcome {
            let removed = self.take_pending(id);
            guard.disarm();
            if removed {
                let reason = match error {
                    McpError::Timeout { .. } => "timeout",
                    _ => "cancelled",
                };
                let _ = tokio::time::timeout(
                    CANCELLATION_NOTIFY_TIMEOUT.min(self.request_timeout),
                    self.notify(
                        "notifications/cancelled",
                        json!({ "requestId": id, "reason": reason }),
                    ),
                )
                .await;
            }
        }
        outcome
    }

    async fn notify(&self, method: &str, params: Value) -> Result<(), McpError> {
        {
            let state = self.state.lock().unwrap();
            if state.closed {
                return Err(McpError::Closed);
            }
        }
        self.send_message(
            crate::protocol::notification_message(method, params),
            &format!("`{method}` notification"),
        )
        .await
    }

    /// 发送也必须受超时约束；server 不读 stdin 时 write_all 会永久阻塞。
    async fn send_message(&self, message: Value, context: &str) -> Result<(), McpError> {
        match tokio::time::timeout(self.request_timeout, self.transport.send(message)).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(error)) => Err(transport_error(error)),
            Err(_) => Err(McpError::Transport {
                message: format!("timed out sending {context}"),
            }),
        }
    }

    async fn read_loop(&self) {
        loop {
            match self.transport.receive().await {
                Ok(Some(message)) => self.dispatch(message),
                Ok(None) => {
                    self.mark_closed(McpError::TransportClosed);
                    break;
                }
                Err(error) => {
                    self.mark_closed(transport_error(error));
                    break;
                }
            }
        }
        // reader 退出后收尾子进程；close 有超时，不会反过来卡住任务。
        let _ = tokio::time::timeout(self.request_timeout, self.transport.close()).await;
    }

    fn dispatch(&self, value: Value) {
        let message: IncomingMessage = match serde_json::from_value(value) {
            Ok(message) => message,
            Err(error) => {
                self.publish_violation(format!("invalid json-rpc message: {error}"));
                return;
            }
        };
        if message.jsonrpc.as_deref() != Some(crate::protocol::JSONRPC_VERSION) {
            self.publish_violation("jsonrpc field must be \"2.0\"".to_owned());
            return;
        }

        if let Some(method) = message.method {
            if let Some(id) = message.id {
                // v1 不实现 server→client 请求（roots/sampling/elicitation），
                // 必须显式回 METHOD_NOT_FOUND，避免 server 等到超时。
                let response = crate::protocol::error_response(
                    &id,
                    crate::protocol::METHOD_NOT_FOUND,
                    &format!("client does not implement `{method}`"),
                );
                let transport = self.transport.clone();
                let request_timeout = self.request_timeout;
                tokio::spawn(async move {
                    let _ = tokio::time::timeout(request_timeout, transport.send(response)).await;
                });
            }
            self.publish(McpNotification {
                method,
                params: message.params,
            });
            return;
        }

        let Some(id) = message.id else {
            self.publish_violation("message has neither method nor id".to_owned());
            return;
        };
        let Some(key) = id.as_u64() else {
            self.publish_violation(format!("response id {id:?} is not numeric"));
            return;
        };
        let result = match message.error {
            Some(error) => Err(McpError::Server {
                code: error.code,
                message: error.message,
                data: error.data,
            }),
            None => Ok(message.result.unwrap_or(Value::Null)),
        };
        self.complete(key, result);
    }

    fn complete(&self, id: u64, result: Result<Value, McpError>) {
        let sender = self.state.lock().unwrap().pending.remove(&id);
        match sender {
            Some(sender) => {
                let _ = sender.send(result);
            }
            None => {
                tracing::debug!(id, "received response for unknown or timed-out request");
            }
        }
    }

    fn take_pending(&self, id: u64) -> bool {
        self.state.lock().unwrap().pending.remove(&id).is_some()
    }

    fn mark_closed(&self, error: McpError) {
        let pending = {
            let mut state = self.state.lock().unwrap();
            state.closed = true;
            std::mem::take(&mut state.pending)
        };
        for (_, sender) in pending {
            let _ = sender.send(Err(error.clone()));
        }
    }

    async fn close(&self) -> Result<(), McpError> {
        self.mark_closed(McpError::Closed);
        let result = match tokio::time::timeout(self.request_timeout, self.transport.close()).await
        {
            Ok(Ok(())) => Ok(()),
            Ok(Err(error)) => Err(transport_error(error)),
            Err(_) => Err(McpError::Transport {
                message: "timed out closing mcp transport".to_owned(),
            }),
        };
        if let Some(handle) = self.reader.lock().unwrap().take() {
            handle.abort();
        }
        result
    }

    fn publish(&self, notification: McpNotification) {
        // 没有订阅者时 send 会失败；通知不是关键路径，不能因此中断 reader。
        let _ = self.notifications.send(notification);
    }

    fn publish_violation(&self, message: String) {
        tracing::warn!(%message, "mcp protocol violation");
        self.publish(McpNotification {
            method: "openbot/protocol_violation".to_owned(),
            params: Some(json!({ "message": message })),
        });
    }
}

fn transport_error(error: McpTransportError) -> McpError {
    match error {
        McpTransportError::Closed => McpError::TransportClosed,
        McpTransportError::Io(message)
        | McpTransportError::Encode(message)
        | McpTransportError::Decode(message) => McpError::Transport { message },
    }
}

/// request future 被 drop（registry 取消/调用方放弃）时移除 pending 并通知 server。
struct PendingGuard {
    inner: Arc<Inner>,
    id: u64,
    armed: bool,
}

impl PendingGuard {
    fn new(inner: Arc<Inner>, id: u64) -> Self {
        Self {
            inner,
            id,
            armed: true,
        }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for PendingGuard {
    fn drop(&mut self) {
        if !self.armed || !self.inner.take_pending(self.id) {
            return;
        }
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let transport = self.inner.transport.clone();
        let timeout = CANCELLATION_NOTIFY_TIMEOUT.min(self.inner.request_timeout);
        let id = self.id;
        runtime.spawn(async move {
            let message = crate::protocol::notification_message(
                "notifications/cancelled",
                json!({ "requestId": id, "reason": "dropped" }),
            );
            let _ = tokio::time::timeout(timeout, transport.send(message)).await;
        });
    }
}

#[cfg(test)]
#[path = "client_test.rs"]
mod tests;
