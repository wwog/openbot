//! JSON-RPC 请求多路复用：pending 表、超时/取消、reader 与通知分发。
//! 负责 transport 之上的 id 关联和生命周期；不负责 MCP 方法语义（client.rs）。
//! 所有锁只做短临界区，不跨 await；future 被 drop 时清理 pending 并通知 server。

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::{broadcast, oneshot};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::client::McpNotification;
use crate::error::McpError;
use crate::protocol::{IncomingMessage, request_message};
use crate::transport::{McpTransport, McpTransportError};

/// 取消通知是 best-effort；超时后不能再次拖住调用方。
const CANCELLATION_NOTIFY_TIMEOUT: Duration = Duration::from_secs(1);

pub(crate) struct RpcClient {
    transport: Arc<dyn McpTransport>,
    state: Mutex<ClientState>,
    next_id: AtomicU64,
    request_timeout: Duration,
    notifications: broadcast::Sender<McpNotification>,
    reader: Mutex<Option<JoinHandle<()>>>,
}

struct ClientState {
    closed: bool,
    pending: HashMap<u64, oneshot::Sender<Result<Value, McpError>>>,
}

impl RpcClient {
    /// 创建客户端并启动 reader；调用方负责随后的 initialize 握手。
    pub(crate) fn start(transport: Arc<dyn McpTransport>, request_timeout: Duration) -> Arc<Self> {
        let (notifications, _) = broadcast::channel(64);
        let client = Arc::new(Self {
            transport,
            state: Mutex::new(ClientState {
                closed: false,
                pending: HashMap::new(),
            }),
            next_id: AtomicU64::new(1),
            request_timeout,
            notifications,
            reader: Mutex::new(None),
        });
        let reader = tokio::spawn({
            let client = client.clone();
            async move { client.read_loop().await }
        });
        *client.reader.lock().unwrap() = Some(reader);
        client
    }

    pub(crate) async fn request(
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

    pub(crate) async fn notify(&self, method: &str, params: Value) -> Result<(), McpError> {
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

    pub(crate) fn subscribe(&self) -> broadcast::Receiver<McpNotification> {
        self.notifications.subscribe()
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.state.lock().unwrap().closed
    }

    /// 关闭传输并中止 reader；重复调用安全。
    pub(crate) async fn close(&self) -> Result<(), McpError> {
        self.mark_closed(McpError::Closed);
        let result = match tokio::time::timeout(self.request_timeout, self.transport.close()).await
        {
            Ok(Ok(())) => Ok(()),
            Ok(Err(error)) => Err(transport_error(error)),
            Err(_) => Err(McpError::Transport {
                message: "timed out closing mcp transport".to_owned(),
            }),
        };
        self.abort_reader();
        result
    }

    /// Drop 路径不能 await：abort reader、失败 pending，子进程由 transport 的 Drop 收尾。
    pub(crate) fn abort_reader(&self) {
        if let Some(handle) = self.reader.lock().unwrap().take() {
            handle.abort();
        }
        self.mark_closed(McpError::Closed);
    }

    #[cfg(test)]
    pub(crate) fn pending_count(&self) -> usize {
        self.state.lock().unwrap().pending.len()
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
    client: Arc<RpcClient>,
    id: u64,
    armed: bool,
}

impl PendingGuard {
    fn new(client: Arc<RpcClient>, id: u64) -> Self {
        Self {
            client,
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
        if !self.armed || !self.client.take_pending(self.id) {
            return;
        }
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let transport = self.client.transport.clone();
        let timeout = CANCELLATION_NOTIFY_TIMEOUT.min(self.client.request_timeout);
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
