//! Bot 对外命令与结果 DTO。
//! 网关只依赖这些类型；bot 内部路由状态不暴露。

use openbot_core::{ClientMsgId, ConversationId, SessionId};
use serde::{Deserialize, Serialize};

/// 一条用户消息；立即返回 Accepted，路由在后台完成。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ingest {
    pub text: String,
    pub client_msg_id: Option<ClientMsgId>,
    /// 显式目标 session：跳过模型路由，直接派发（快路径）。
    pub target_session: Option<SessionId>,
}

impl Ingest {
    #[must_use]
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            client_msg_id: None,
            target_session: None,
        }
    }

    #[must_use]
    pub fn with_client_msg_id(mut self, id: ClientMsgId) -> Self {
        self.client_msg_id = Some(id);
        self
    }

    #[must_use]
    pub fn with_target_session(mut self, session_id: SessionId) -> Self {
        self.target_session = Some(session_id);
        self
    }
}

/// 入队成功；position 是当前 Bot 队列位置。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotAccepted {
    pub conversation: ConversationId,
    pub client_msg_id: ClientMsgId,
    pub queue_position: usize,
}

/// Ingest 的 Reply 包装：保留 QueueFull/EmptyInput 原因供网关映射。
#[derive(Clone, Debug, kameo::Reply)]
pub struct BotIngestReply {
    pub result: Result<BotAccepted, BotRejected>,
}

/// 入队拒绝。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum BotRejected {
    #[error("bot input is empty")]
    EmptyInput,
    #[error("bot queue is full (limit {limit})")]
    QueueFull { limit: usize },
    #[error("bot actor is not running")]
    NotRunning,
}

/// 显式写入 conversation→session 绑定；TTL 由 BotSpec 决定。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BindSession {
    pub session_id: SessionId,
}

/// 清除绑定。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unbind;

/// BotActor 运行配置。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BotActorConfig {
    pub max_queue_depth: usize,
}

impl Default for BotActorConfig {
    fn default() -> Self {
        Self { max_queue_depth: 8 }
    }
}
