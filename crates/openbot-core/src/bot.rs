//! Bot 定义与路由决定。
//! BotSpec 是不可变前台定义；BotDecision 是模型一次结构化路由的输出。
//! 不负责执行分派、绑定存储或会话历史；这些在 actors/store。

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::ids::{AgentRef, BotId, SessionId};
use crate::spec::{ModelRef, PromptPlan};

/// 前台 Bot 的不可变定义。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotSpec {
    pub id: BotId,
    pub version: u32,
    pub model: ModelRef,
    pub prompt: PromptPlan,
    /// Bot 派发时使用的 Agent 版本。
    pub agent: AgentRef,
    /// Bot 创建 session 时的默认工作区。
    pub session_cwd: PathBuf,
    /// 路由模型轮数上限；架构约定最多 2 轮。
    pub max_model_rounds: u8,
    /// conversation→session 绑定的 TTL。
    pub binding_ttl_ms: u64,
}

impl BotSpec {
    #[must_use]
    pub fn new(
        id: BotId,
        version: u32,
        model: ModelRef,
        prompt: PromptPlan,
        agent: AgentRef,
        session_cwd: PathBuf,
    ) -> Self {
        Self {
            id,
            version,
            model,
            prompt,
            agent,
            session_cwd,
            max_model_rounds: 2,
            binding_ttl_ms: 24 * 60 * 60 * 1000,
        }
    }

    pub fn validate(&self) -> Result<(), BotSpecError> {
        if self.version == 0 {
            return Err(BotSpecError::new("bot version must be >= 1"));
        }
        if self.model.provider.trim().is_empty() || self.model.model.trim().is_empty() {
            return Err(BotSpecError::new(
                "bot model provider and name must be non-empty",
            ));
        }
        if !(1..=2).contains(&self.max_model_rounds) {
            return Err(BotSpecError::new("max_model_rounds must be 1 or 2"));
        }
        if self.binding_ttl_ms == 0 {
            return Err(BotSpecError::new("binding_ttl_ms must be > 0"));
        }
        if self.session_cwd.as_os_str().is_empty() {
            return Err(BotSpecError::new("session_cwd must be non-empty"));
        }
        Ok(())
    }

    /// 实际使用的轮数；即使 spec 被手工改大也只允许 2。
    #[must_use]
    pub fn effective_rounds(&self) -> u8 {
        self.max_model_rounds.clamp(1, 2)
    }
}

/// 路由动作。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BotDecisionAction {
    /// 直接回复用户，不进入 session。
    Reply,
    /// 询问澄清，相当于一次必须回应的 Reply。
    Ask,
    /// 静默忽略（例如重复消息/噪声）。
    Ignore,
    /// 派发到指定 session。
    Dispatch,
    /// 创建/复用一个 session 后派发。
    EnsureSession,
}

impl BotDecisionAction {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Reply => "reply",
            Self::Ask => "ask",
            Self::Ignore => "ignore",
            Self::Dispatch => "dispatch",
            Self::EnsureSession => "ensure_session",
        }
    }
}

/// 模型的一次结构化路由输出；不落盘，审计由 BotEvent/后续 store 负责。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotDecision {
    pub action: BotDecisionAction,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub session_id: Option<SessionId>,
    #[serde(default)]
    pub reason: Option<String>,
    /// 可选：本轮要写入 conversation memory 的事实。
    #[serde(default)]
    pub remember: Option<String>,
}

impl BotDecision {
    /// 校验动作所需字段；失败时 Bot 会走 fallback 而不是执行半套。
    pub fn validate(&self) -> Result<(), BotSpecError> {
        match self.action {
            BotDecisionAction::Reply | BotDecisionAction::Ask => {
                if self
                    .text
                    .as_deref()
                    .is_none_or(|text| text.trim().is_empty())
                {
                    return Err(BotSpecError::new("reply/ask requires non-empty text"));
                }
            }
            BotDecisionAction::Dispatch => {
                if self.session_id.is_none() {
                    return Err(BotSpecError::new("dispatch requires session_id"));
                }
                if self
                    .text
                    .as_deref()
                    .is_none_or(|text| text.trim().is_empty())
                {
                    return Err(BotSpecError::new("dispatch requires text for the session"));
                }
            }
            BotDecisionAction::EnsureSession => {
                if self
                    .text
                    .as_deref()
                    .is_none_or(|text| text.trim().is_empty())
                {
                    return Err(BotSpecError::new("ensure_session requires text"));
                }
            }
            BotDecisionAction::Ignore => {}
        }
        Ok(())
    }
}

/// BotSpec 校验错误。
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct BotSpecError {
    message: String,
}

impl BotSpecError {
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

#[cfg(test)]
#[path = "bot_test.rs"]
mod tests;
