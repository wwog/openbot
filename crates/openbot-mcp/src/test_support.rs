//! 单测共享的进程内 MCP fake transport；仅 `cfg(test)` 编译。
//! 负责把客户端发出的 rmcp 消息转成 JSON 交给测试脚本，并注入任意响应。
//! 不模拟网络延迟；消息序列化/反序列化走 rmcp 自己的 wire 类型，避免测试自造协议。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use rmcp::service::{RoleClient, RxJsonRpcMessage, TxJsonRpcMessage};
use rmcp::transport::Transport;
use serde_json::{Value, json};
use tokio::sync::{Notify, mpsc};

/// 测试侧句柄：读客户端请求，写服务端响应。
pub struct FakeHandle {
    pub outgoing: mpsc::UnboundedReceiver<Value>,
    pub incoming: mpsc::UnboundedSender<Value>,
}

pub struct FakeTransport {
    inner: Arc<FakeInner>,
}

impl Clone for FakeTransport {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
        }
    }
}

struct FakeInner {
    outgoing: mpsc::UnboundedSender<Value>,
    incoming: tokio::sync::Mutex<mpsc::UnboundedReceiver<Value>>,
    closed: AtomicBool,
    notify: Notify,
    sent: Mutex<Vec<Value>>,
}

pub fn fake_transport() -> (FakeTransport, FakeHandle) {
    let (outgoing, outgoing_rx) = mpsc::unbounded_channel();
    let (incoming_tx, incoming_rx) = mpsc::unbounded_channel();
    let transport = FakeTransport {
        inner: Arc::new(FakeInner {
            outgoing,
            incoming: tokio::sync::Mutex::new(incoming_rx),
            closed: AtomicBool::new(false),
            notify: Notify::new(),
            sent: Mutex::new(Vec::new()),
        }),
    };
    (
        transport,
        FakeHandle {
            outgoing: outgoing_rx,
            incoming: incoming_tx,
        },
    )
}

impl FakeTransport {
    /// 客户端实际发出的全部消息，含 notification。
    pub fn sent(&self) -> Vec<Value> {
        self.inner.sent.lock().unwrap().clone()
    }
}

impl Transport<RoleClient> for FakeTransport {
    type Error = std::io::Error;

    fn send(
        &mut self,
        item: TxJsonRpcMessage<RoleClient>,
    ) -> impl std::future::Future<Output = Result<(), Self::Error>> + Send + 'static {
        let value = serde_json::to_value(&item).expect("client message must serialize");
        self.inner.sent.lock().unwrap().push(value.clone());
        if self.inner.closed.load(Ordering::SeqCst) {
            return std::future::ready(Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "fake transport closed",
            )));
        }
        if self.inner.outgoing.send(value).is_err() {
            return std::future::ready(Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "fake server gone",
            )));
        }
        std::future::ready(Ok(()))
    }

    async fn receive(&mut self) -> Option<RxJsonRpcMessage<RoleClient>> {
        if self.inner.closed.load(Ordering::SeqCst) {
            return None;
        }
        let mut incoming = self.inner.incoming.lock().await;
        tokio::select! {
            message = incoming.recv() => {
                message.and_then(|value| serde_json::from_value(value).ok())
            }
            () = self.inner.notify.notified() => None,
        }
    }

    fn close(&mut self) -> impl std::future::Future<Output = Result<(), Self::Error>> + Send {
        self.inner.closed.store(true, Ordering::SeqCst);
        // notify_one 会留下 permit，即使 reader 尚未 poll notified 也能被唤醒。
        self.inner.notify.notify_one();
        std::future::ready(Ok(()))
    }
}

/// 构造成功响应；id 原样复制以校验请求关联。
pub fn result_response(request: &Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": request.get("id").cloned().unwrap_or(Value::Null),
        "result": result
    })
}

pub fn error_response(request: &Value, code: i64, message: &str, data: Option<Value>) -> Value {
    let mut error = json!({ "code": code, "message": message });
    if let Some(data) = data {
        error["data"] = data;
    }
    json!({
        "jsonrpc": "2.0",
        "id": request.get("id").cloned().unwrap_or(Value::Null),
        "error": error
    })
}

pub fn notification(method: &str, params: Option<Value>) -> Value {
    let mut message = json!({ "jsonrpc": "2.0", "method": method });
    if let Some(params) = params {
        message["params"] = params;
    }
    message
}

pub fn initialize_result(protocol_version: &str, capabilities: Value) -> Value {
    json!({
        "protocolVersion": protocol_version,
        "capabilities": capabilities,
        "serverInfo": { "name": "fake", "version": "0.1.0" },
        "instructions": "fake instructions"
    })
}

pub fn tools_capability() -> Value {
    json!({ "tools": { "listChanged": false } })
}

pub fn tool(name: &str, description: &str, schema: Value) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": schema
    })
}

pub fn empty_object_schema() -> Value {
    json!({ "type": "object", "properties": {} })
}
