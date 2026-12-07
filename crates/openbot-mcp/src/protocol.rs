//! MCP/JSON-RPC 2.0 线格式：信封、initialize、tools DTO 与内容块转换。
//! 负责逐行 JSON 的编解码与未知内容块的显式标记；不负责传输和请求关联。
//! 协议版本走 allowlist：未知版本报结构化错误，不静默降级。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// JSON-RPC 版本固定值。
pub const JSONRPC_VERSION: &str = "2.0";
/// 客户端首选协议版本。
pub const MCP_PROTOCOL_VERSION: &str = "2025-06-18";
/// 可接受的服务端协议版本；超出范围必须显式失败。
pub const MCP_SUPPORTED_PROTOCOL_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

pub const METHOD_NOT_FOUND: i64 = -32601;
pub const INVALID_PARAMS: i64 = -32602;
pub const INTERNAL_ERROR: i64 = -32603;

/// JSON-RPC 请求 id；规范允许数字或字符串，部分网关会把数字串化。
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RequestId {
    Number(u64),
    String(String),
}

impl RequestId {
    /// 关联响应时接受数字和数字字符串；其他字符串返回 None。
    #[must_use]
    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Self::Number(value) => Some(*value),
            Self::String(value) => value.parse().ok(),
        }
    }
}

impl From<u64> for RequestId {
    fn from(value: u64) -> Self {
        Self::Number(value)
    }
}

/// 客户端/服务端实现信息。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Implementation {
    pub name: String,
    pub version: String,
}

/// 客户端能力声明；v1 不声明 roots/sampling/elicitation。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientCapabilities {}

/// initialize 请求参数。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InitializeParams {
    pub protocol_version: String,
    pub capabilities: ClientCapabilities,
    pub client_info: Implementation,
}

/// tools 能力；`listChanged` 只是提示，不改变拉取策略。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolsCapability {
    #[serde(default)]
    pub list_changed: bool,
}

/// 服务端能力快照；未识别的能力保留在 `extra` 供诊断。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerCapabilities {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<ToolsCapability>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resources: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompts: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logging: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub experimental: Option<Value>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// initialize 响应结果。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InitializeResult {
    pub protocol_version: String,
    #[serde(default)]
    pub capabilities: ServerCapabilities,
    pub server_info: Implementation,
    #[serde(default)]
    pub instructions: Option<String>,
}

impl InitializeResult {
    /// tools 能力是否存在；缺失时调用方必须返回 UnsupportedCapability。
    #[must_use]
    pub fn supports_tools(&self) -> bool {
        self.capabilities.tools.is_some()
    }
}

/// tools/list 返回的单个工具。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpTool {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub input_schema: Option<Value>,
    #[serde(default)]
    pub annotations: Option<Value>,
    #[serde(default)]
    pub output_schema: Option<Value>,
}

/// tools/list 响应结果。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListToolsResult {
    #[serde(default)]
    pub tools: Vec<McpTool>,
    #[serde(default)]
    pub next_cursor: Option<String>,
}

/// tools/call 响应参数。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CallToolParams {
    pub name: String,
    #[serde(default)]
    pub arguments: Option<Value>,
}

/// 一个内容块；无法映射到模型 ContentPart 的类型显式标记。
#[derive(Clone, Debug, PartialEq)]
pub enum McpContent {
    Text(String),
    Image {
        media_type: String,
        data: String,
    },
    Unsupported {
        kind: String,
        summary: Option<String>,
    },
}

impl McpContent {
    /// 解析单个内容块；未知/残缺结构不失败整个调用，而是标记为 Unsupported。
    #[must_use]
    pub fn from_value(value: &Value) -> Self {
        let kind = value
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        match kind {
            "text" => match value.get("text").and_then(Value::as_str) {
                Some(text) => Self::Text(text.to_owned()),
                None => Self::Unsupported {
                    kind: "text".to_owned(),
                    summary: Some("missing `text` field".to_owned()),
                },
            },
            "image" => match (
                value.get("data").and_then(Value::as_str),
                value.get("mimeType").and_then(Value::as_str),
            ) {
                (Some(data), Some(media_type)) => Self::Image {
                    media_type: media_type.to_owned(),
                    data: data.to_owned(),
                },
                _ => Self::Unsupported {
                    kind: "image".to_owned(),
                    summary: Some("missing `data`/`mimeType`".to_owned()),
                },
            },
            "resource_link" => Self::Unsupported {
                kind: "resource_link".to_owned(),
                summary: Some(resource_summary(value, "uri")),
            },
            "resource" => Self::Unsupported {
                kind: "resource".to_owned(),
                summary: Some(resource_summary(value, "resource")),
            },
            other => Self::Unsupported {
                kind: other.to_owned(),
                summary: None,
            },
        }
    }
}

/// tools/call 结果。
#[derive(Clone, Debug, PartialEq)]
pub struct McpCallToolResult {
    pub content: Vec<McpContent>,
    pub is_error: bool,
    pub structured_content: Option<Value>,
}

impl McpCallToolResult {
    /// 解析响应；缺省 content 视为空列表。
    pub fn from_value(value: Value) -> Result<Self, String> {
        let wire: CallToolResultWire =
            serde_json::from_value(value).map_err(|error| error.to_string())?;
        Ok(Self {
            content: wire.content.iter().map(McpContent::from_value).collect(),
            is_error: wire.is_error,
            structured_content: wire.structured_content,
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CallToolResultWire {
    #[serde(default)]
    content: Vec<Value>,
    #[serde(default)]
    is_error: bool,
    #[serde(default)]
    structured_content: Option<Value>,
}

/// 收到的 JSON-RPC 消息；按是否带 method/id 分类。
#[derive(Clone, Debug, Deserialize)]
pub struct IncomingMessage {
    #[serde(default)]
    pub jsonrpc: Option<String>,
    #[serde(default)]
    pub id: Option<RequestId>,
    #[serde(default)]
    pub method: Option<String>,
    #[serde(default)]
    pub params: Option<Value>,
    #[serde(default)]
    pub result: Option<Value>,
    #[serde(default)]
    pub error: Option<JsonRpcError>,
}

impl IncomingMessage {
    #[must_use]
    pub fn is_response(&self) -> bool {
        self.method.is_none() && self.id.is_some()
    }

    #[must_use]
    pub fn is_server_request(&self) -> bool {
        self.method.is_some() && self.id.is_some()
    }
}

/// JSON-RPC 错误对象。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct JsonRpcError {
    pub code: i64,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

/// 构造请求；`params` 为 Null 时省略该字段。
#[must_use]
pub fn request_message(id: u64, method: &str, params: Value) -> Value {
    let mut message = Map::new();
    message.insert("jsonrpc".to_owned(), json!(JSONRPC_VERSION));
    message.insert("id".to_owned(), json!(id));
    message.insert("method".to_owned(), json!(method));
    if !params.is_null() {
        message.insert("params".to_owned(), params);
    }
    Value::Object(message)
}

/// 构造通知；通知不带 id，服务端不得回复。
#[must_use]
pub fn notification_message(method: &str, params: Value) -> Value {
    let mut message = Map::new();
    message.insert("jsonrpc".to_owned(), json!(JSONRPC_VERSION));
    message.insert("method".to_owned(), json!(method));
    if !params.is_null() {
        message.insert("params".to_owned(), params);
    }
    Value::Object(message)
}

/// 构造错误响应；用于拒绝服务端发起的请求（本客户端不实现）。
#[must_use]
pub fn error_response(id: &RequestId, code: i64, message: &str) -> Value {
    let mut response = Map::new();
    response.insert("jsonrpc".to_owned(), json!(JSONRPC_VERSION));
    response.insert(
        "id".to_owned(),
        serde_json::to_value(id).unwrap_or(Value::Null),
    );
    response.insert(
        "error".to_owned(),
        json!({ "code": code, "message": message }),
    );
    Value::Object(response)
}

fn resource_summary(value: &Value, key: &str) -> String {
    // resource_link 的 uri/name 在顶层；resource 把它们嵌在 `resource` 对象里。
    let target = value
        .get(key)
        .filter(|candidate| candidate.is_object())
        .unwrap_or(value);
    let uri = target.get("uri").and_then(Value::as_str).unwrap_or("");
    let name = target.get("name").and_then(Value::as_str).unwrap_or("");
    match (name.is_empty(), uri.is_empty()) {
        (false, false) => format!("{name} ({uri})"),
        (false, true) => name.to_owned(),
        (true, false) => uri.to_owned(),
        (true, true) => String::new(),
    }
}

#[cfg(test)]
#[path = "protocol_test.rs"]
mod tests;
