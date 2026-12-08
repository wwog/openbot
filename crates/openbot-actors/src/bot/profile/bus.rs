//! Profile Bot 实时事件总线；SSE/UI 只消费这些事件。
//! 有界 broadcast；慢订阅者 lagged，不阻塞 turn。
//! 不持久化；消息历史在 ConversationStore，durable 事件后续由 BotThread 日志补齐。

use openbot_core::{BotId, BotTurnId, ClientMsgId, ConversationId, SessionId};
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;

/// Bot 运行时事件。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ProfileBotEvent {
    Accepted {
        bot_id: BotId,
        thread_id: ConversationId,
        client_msg_id: ClientMsgId,
        turn_id: BotTurnId,
        queue_position: usize,
    },
    Thinking {
        bot_id: BotId,
        thread_id: ConversationId,
        turn_id: BotTurnId,
        step: u32,
    },
    ToolCall {
        bot_id: BotId,
        thread_id: ConversationId,
        turn_id: BotTurnId,
        name: String,
        arguments: serde_json::Value,
    },
    ToolResult {
        bot_id: BotId,
        thread_id: ConversationId,
        turn_id: BotTurnId,
        name: String,
        output: String,
        is_error: bool,
    },
    Reply {
        bot_id: BotId,
        thread_id: ConversationId,
        turn_id: BotTurnId,
        text: String,
    },
    Dispatched {
        bot_id: BotId,
        thread_id: ConversationId,
        turn_id: BotTurnId,
        session_id: SessionId,
    },
    Stopped {
        bot_id: BotId,
        thread_id: ConversationId,
        turn_id: BotTurnId,
        reason: String,
    },
    ParentStopped {
        bot_id: BotId,
        thread_id: ConversationId,
        turn_id: BotTurnId,
        parent_turn_id: BotTurnId,
    },
    Failed {
        bot_id: BotId,
        thread_id: ConversationId,
        turn_id: BotTurnId,
        message: String,
        retryable: bool,
    },
}

impl ProfileBotEvent {
    #[must_use]
    pub fn bot_id(&self) -> &BotId {
        match self {
            Self::Accepted { bot_id, .. }
            | Self::Thinking { bot_id, .. }
            | Self::ToolCall { bot_id, .. }
            | Self::ToolResult { bot_id, .. }
            | Self::Reply { bot_id, .. }
            | Self::Dispatched { bot_id, .. }
            | Self::Stopped { bot_id, .. }
            | Self::ParentStopped { bot_id, .. }
            | Self::Failed { bot_id, .. } => bot_id,
        }
    }

    #[must_use]
    pub fn thread_id(&self) -> &ConversationId {
        match self {
            Self::Accepted { thread_id, .. }
            | Self::Thinking { thread_id, .. }
            | Self::ToolCall { thread_id, .. }
            | Self::ToolResult { thread_id, .. }
            | Self::Reply { thread_id, .. }
            | Self::Dispatched { thread_id, .. }
            | Self::Stopped { thread_id, .. }
            | Self::ParentStopped { thread_id, .. }
            | Self::Failed { thread_id, .. } => thread_id,
        }
    }
}

/// Profile Bot 事件广播。
#[derive(Clone, Debug)]
pub struct ProfileBotBus {
    tx: broadcast::Sender<ProfileBotEvent>,
}

impl Default for ProfileBotBus {
    fn default() -> Self {
        let (tx, _) = broadcast::channel(256);
        Self { tx }
    }
}

impl ProfileBotBus {
    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<ProfileBotEvent> {
        self.tx.subscribe()
    }

    pub fn publish(&self, event: ProfileBotEvent) -> bool {
        self.tx.send(event).is_ok()
    }

    #[must_use]
    pub fn subscriber_count(&self) -> usize {
        self.tx.receiver_count()
    }
}
