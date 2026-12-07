//! 协议层错误：类型、阶段、可重试性与 retry-after。
//! 错误信息不得包含 api_key、Authorization header 或完整请求体。
//! emitted_output 决定 TurnWorker 是否能安全重试。

use std::time::Duration;

/// 错误分类。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelErrorKind {
    Auth,
    RateLimit,
    Timeout,
    Unavailable,
    InvalidRequest,
    ContextLength,
    ContentFilter,
    UnsupportedCapability,
    Protocol,
    EmptyResponse,
    Truncated,
    Cancelled,
    Internal,
}

/// 错误发生阶段；用于判断能否重试。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorPhase {
    Preflight,
    Connect,
    Headers,
    Stream,
    Decode,
    Finalize,
}

/// 结构化模型错误。
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{kind:?} ({phase:?}): {message}")]
pub struct ModelError {
    pub kind: ModelErrorKind,
    pub message: String,
    pub phase: ErrorPhase,
    pub retryable: bool,
    pub retry_after: Option<Duration>,
    pub provider_status: Option<u16>,
    pub provider_code: Option<String>,
    pub emitted_output: bool,
}

impl ModelError {
    #[must_use]
    pub fn new(kind: ModelErrorKind, phase: ErrorPhase, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            phase,
            retryable: false,
            retry_after: None,
            provider_status: None,
            provider_code: None,
            emitted_output: false,
        }
    }
}

#[cfg(test)]
#[path = "error_test.rs"]
mod tests;
