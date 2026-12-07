//! Turn 终态与错误分类。
//! 预期终止（完成/超预算/取消/恢复中断）都走 TurnOutcome；
//! TurnError 只表示模型/工具/策略/上下文失败，宿主不变量故障另走 TurnLoopError。

use serde::{Deserialize, Serialize};

use openbot_model::StopReason;

/// 一次 turn 的累计用量。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnUsage {
    pub steps: u32,
    pub tool_calls: u32,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub reasoning_tokens: u64,
    pub cached_prompt_tokens: u64,
}

impl TurnUsage {
    /// 合并一次模型响应的 usage；provider 未报告时保持原值。
    pub fn record_model_usage(&mut self, usage: Option<&openbot_model::ModelUsage>) {
        if let Some(usage) = usage {
            self.prompt_tokens = self
                .prompt_tokens
                .saturating_add(u64::from(usage.prompt_tokens));
            self.completion_tokens = self
                .completion_tokens
                .saturating_add(u64::from(usage.completion_tokens));
            self.reasoning_tokens = self
                .reasoning_tokens
                .saturating_add(u64::from(usage.reasoning_tokens));
            self.cached_prompt_tokens = self
                .cached_prompt_tokens
                .saturating_add(u64::from(usage.cached_prompt_tokens));
        }
    }
}

/// 预算/长度导致的非失败终止。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IncompleteReason {
    MaxSteps,
    MaxToolCalls,
    MaxTokens,
    Timeout,
}

/// 取消来源；用户取消与关机取消在 UI 上要能区分。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CancelReason {
    User,
    Superseded,
    Shutdown,
    Policy,
}

/// 失败分类。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnErrorKind {
    Model,
    Tool,
    Policy,
    Context,
    Budget,
    Internal,
}

/// 结构化 turn 错误；不含密钥。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[error("{kind:?}: {message}")]
pub struct TurnError {
    pub kind: TurnErrorKind,
    pub message: String,
    pub retryable: bool,
    pub provider_status: Option<u16>,
    pub provider_code: Option<String>,
}

impl TurnError {
    #[must_use]
    pub fn new(kind: TurnErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            retryable: false,
            provider_status: None,
            provider_code: None,
        }
    }

    #[must_use]
    pub fn retryable(mut self, retryable: bool) -> Self {
        self.retryable = retryable;
        self
    }

    #[must_use]
    pub fn with_provider(mut self, status: u16, code: Option<String>) -> Self {
        self.provider_status = Some(status);
        self.provider_code = code;
        self
    }
}

impl From<openbot_model::ModelError> for TurnError {
    fn from(error: openbot_model::ModelError) -> Self {
        use openbot_model::ModelErrorKind;
        let kind = match error.kind {
            ModelErrorKind::InvalidRequest
            | ModelErrorKind::ContextLength
            | ModelErrorKind::UnsupportedCapability
            | ModelErrorKind::Protocol
            | ModelErrorKind::EmptyResponse
            | ModelErrorKind::Truncated => TurnErrorKind::Model,
            ModelErrorKind::Auth
            | ModelErrorKind::RateLimit
            | ModelErrorKind::Timeout
            | ModelErrorKind::Unavailable
            | ModelErrorKind::Internal => TurnErrorKind::Model,
            ModelErrorKind::Cancelled => TurnErrorKind::Internal,
            ModelErrorKind::ContentFilter => TurnErrorKind::Policy,
        };
        Self {
            kind,
            message: error.message,
            retryable: error.retryable,
            provider_status: error.provider_status,
            provider_code: error.provider_code,
        }
    }
}

/// Turn 的最终结果；只能写一次。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum TurnOutcome {
    Completed {
        stop: StopReason,
        usage: TurnUsage,
    },
    Incomplete {
        reason: IncompleteReason,
        usage: TurnUsage,
    },
    Cancelled {
        reason: CancelReason,
        usage: TurnUsage,
    },
    Interrupted {
        usage: TurnUsage,
        /// 崩溃发生在模型/工具中途时 usage 可能不完整。
        usage_complete: bool,
    },
    Failed {
        error: TurnError,
        usage: TurnUsage,
    },
}

impl TurnOutcome {
    #[must_use]
    pub fn usage(&self) -> &TurnUsage {
        match self {
            Self::Completed { usage, .. }
            | Self::Incomplete { usage, .. }
            | Self::Cancelled { usage, .. }
            | Self::Interrupted { usage, .. }
            | Self::Failed { usage, .. } => usage,
        }
    }

    #[must_use]
    pub fn is_completed(&self) -> bool {
        matches!(self, Self::Completed { .. })
    }
}

#[cfg(test)]
#[path = "outcome_test.rs"]
mod tests;
