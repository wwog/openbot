//! Profile Bot 的命令与 DTO：Ingest/Stop/Derived/WorkerDone。
//! 只做消息载体；调度、模型调用和存储都在 actor/worker。

use openbot_core::{BotId, BotTurnId, ClientMsgId, ConversationId, SessionId};

use super::chain::ChainEnvelope;

/// 一条用户消息；立即 Accepted，实际 turn 在后台执行。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ingest {
    pub text: String,
    pub client_msg_id: Option<ClientMsgId>,
    /// Bot-to-bot 消息携带链信封；用户消息为 None，由 actor 建根信封。
    pub envelope: Option<ChainEnvelope>,
}

impl Ingest {
    #[must_use]
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            client_msg_id: None,
            envelope: None,
        }
    }

    #[must_use]
    pub fn with_client_msg_id(mut self, id: ClientMsgId) -> Self {
        self.client_msg_id = Some(id);
        self
    }

    #[must_use]
    pub fn with_envelope(mut self, envelope: ChainEnvelope) -> Self {
        self.envelope = Some(envelope);
        self
    }
}

/// 入队成功回执。
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Accepted {
    pub bot_id: BotId,
    pub thread_id: ConversationId,
    pub client_msg_id: ClientMsgId,
    pub turn_id: BotTurnId,
    pub queue_position: usize,
}

/// Ingest 的 Reply 包装。
#[derive(Clone, Debug, kameo::Reply)]
pub struct IngestReply {
    pub result: Result<Accepted, Rejected>,
}

/// 入队拒绝。
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, thiserror::Error)]
pub enum Rejected {
    #[error("bot input is empty")]
    EmptyInput,
    #[error("bot queue is full (limit {limit})")]
    QueueFull { limit: usize },
    #[error("bot chain limit: {0}")]
    ChainLimit(String),
    #[error("bot actor is not running")]
    NotRunning,
}

/// 停止当前/指定 turn；默认同时停派生 Session。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stop {
    pub turn_id: Option<BotTurnId>,
    pub stop_derived_sessions: bool,
}

impl Default for Stop {
    fn default() -> Self {
        Self {
            turn_id: None,
            stop_derived_sessions: true,
        }
    }
}

/// 停止回执；`stopped` 是实际被取消的 turn。
#[derive(Clone, Debug, PartialEq, Eq, kameo::Reply, serde::Serialize, serde::Deserialize)]
pub struct StopReply {
    pub stopped: Option<BotTurnId>,
}

/// Worker 通知 actor：该 turn 派生了一个 Session，用于 stop 级联。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Derived {
    pub turn_id: BotTurnId,
    pub session_id: SessionId,
}

/// Worker 通知 actor：该 turn 派生了一个 Bot turn，用于 parent_stopped 传播。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DerivedBotTurn {
    pub parent_turn_id: BotTurnId,
    pub bot_id: BotId,
    pub thread_id: ConversationId,
    pub turn_id: BotTurnId,
}

/// 上游 turn 已停止；只通知，不自动取消。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParentStopped {
    pub turn_id: BotTurnId,
    pub parent_turn_id: BotTurnId,
}

/// Worker 结束回报；actor 只负责启动下一条。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkerDone {
    pub turn_id: BotTurnId,
}

/// Profile Bot actor 运行配置。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActorConfig {
    pub max_queue_depth: usize,
}

impl Default for ActorConfig {
    fn default() -> Self {
        Self { max_queue_depth: 8 }
    }
}
