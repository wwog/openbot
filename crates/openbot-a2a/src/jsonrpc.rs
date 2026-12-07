//! JSON-RPC 2.0 请求/响应与错误码。
//! 只做 wire 类型与序列化；方法分发在 service.rs。
//! 响应始终 HTTP 200，错误在 JSON-RPC error 层。

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 标准 JSON-RPC 错误码 + A2A 自定义错误。
pub mod codes {
    pub const PARSE_ERROR: i64 = -32700;
    pub const INVALID_REQUEST: i64 = -32600;
    pub const METHOD_NOT_FOUND: i64 = -32601;
    pub const INVALID_PARAMS: i64 = -32602;
    pub const INTERNAL_ERROR: i64 = -32603;
    pub const TASK_NOT_FOUND: i64 = -32001;
    pub const SESSION_NOT_FOUND: i64 = -32002;
    pub const TASK_REJECTED: i64 = -32003;
    pub const AUTH_REQUIRED: i64 = -32010;
    pub const RATE_LIMITED: i64 = -32011;
}

/// JSON-RPC 请求。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct JsonRpcRequest {
    pub jsonrpc: String,
    #[serde(default)]
    pub id: Value,
    pub method: String,
    #[serde(default)]
    pub params: Option<Value>,
}

/// JSON-RPC 错误。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct JsonRpcError {
    pub code: i64,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl JsonRpcError {
    #[must_use]
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }
}

/// JSON-RPC 响应。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct JsonRpcResponse {
    pub jsonrpc: String,
    pub id: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<JsonRpcError>,
}

impl JsonRpcResponse {
    #[must_use]
    pub fn ok(id: Value, result: Value) -> Self {
        Self {
            jsonrpc: "2.0".to_owned(),
            id,
            result: Some(result),
            error: None,
        }
    }

    #[must_use]
    pub fn err(id: Value, error: JsonRpcError) -> Self {
        Self {
            jsonrpc: "2.0".to_owned(),
            id,
            result: None,
            error: Some(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn error_response_is_golden() {
        let response = JsonRpcResponse::err(
            json!(1),
            JsonRpcError::new(codes::METHOD_NOT_FOUND, "Method not found"),
        );
        assert_eq!(
            serde_json::to_value(response).expect("json"),
            json!({
                "jsonrpc": "2.0",
                "id": 1,
                "error": {"code": -32601, "message": "Method not found"}
            })
        );
    }

    #[test]
    fn request_deserializes_optional_params() {
        let request: JsonRpcRequest =
            serde_json::from_value(json!({"jsonrpc":"2.0","id":"x","method":"GetTask"}))
                .expect("req");
        assert_eq!(request.id, json!("x"));
        assert!(request.params.is_none());
    }
}
