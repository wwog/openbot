//! 单测共享的进程内 MCP fake transport；仅 `cfg(test)` 编译。
//! 负责把客户端发出的消息交给测试脚本，并注入任意响应；不模拟网络延迟。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use serde_json::{Value, json};
use tokio::sync::{Notify, mpsc};

use crate::transport::{McpTransport, McpTransportError};

/// 测试侧句柄：读客户端请求，写服务端响应。
pub struct FakeHandle {
    pub outgoing: mpsc::UnboundedReceiver<Value>,
    pub incoming: mpsc::UnboundedSender<Value>,
}

pub struct FakeTransport {
    outgoing: mpsc::UnboundedSender<Value>,
    incoming: tokio::sync::Mutex<mpsc::UnboundedReceiver<Value>>,
    closed: AtomicBool,
    notify: Notify,
    sent: Mutex<Vec<Value>>,
}

pub fn fake_transport() -> (Arc<FakeTransport>, FakeHandle) {
    let (outgoing, outgoing_rx) = mpsc::unbounded_channel();
    let (incoming_tx, incoming_rx) = mpsc::unbounded_channel();
    let transport = Arc::new(FakeTransport {
        outgoing,
        incoming: tokio::sync::Mutex::new(incoming_rx),
        closed: AtomicBool::new(false),
        notify: Notify::new(),
        sent: Mutex::new(Vec::new()),
    });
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
        self.sent.lock().unwrap().clone()
    }
}

#[async_trait]
impl McpTransport for FakeTransport {
    async fn send(&self, message: Value) -> Result<(), McpTransportError> {
        if self.closed.load(Ordering::SeqCst) {
            return Err(McpTransportError::Closed);
        }
        self.sent.lock().unwrap().push(message.clone());
        self.outgoing
            .send(message)
            .map_err(|_| McpTransportError::Closed)
    }

    async fn receive(&self) -> Result<Option<Value>, McpTransportError> {
        let mut incoming = self.incoming.lock().await;
        if self.closed.load(Ordering::SeqCst) {
            return Ok(None);
        }
        tokio::select! {
            message = incoming.recv() => Ok(message),
            () = self.notify.notified() => Ok(None),
        }
    }

    async fn close(&self) -> Result<(), McpTransportError> {
        self.closed.store(true, Ordering::SeqCst);
        // notify_one 会留下 permit，即使 reader 尚未 poll notified 也能被唤醒。
        self.notify.notify_one();
        Ok(())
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
