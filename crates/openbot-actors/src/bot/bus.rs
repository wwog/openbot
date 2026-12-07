//! Bot 事件总线：Accepted/Thinking/Decision/Reply/Dispatched/Failed。
//! 有界 broadcast；慢订阅者 lagged，不阻塞路由。
//! 不负责持久化；conversation 消息与绑定在 store。

use openbot_core::{BotDecisionAction, ClientMsgId, ConversationId, MemoryId, SessionId};
use openbot_store::ConversationMessage;
use tokio::sync::broadcast;

/// Bot 事件；网关/UI 只消费这些。
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BotEvent {
    Accepted {
        conversation: ConversationId,
        client_msg_id: ClientMsgId,
        queue_position: usize,
    },
    Message {
        conversation: ConversationId,
        message: ConversationMessage,
    },
    Thinking {
        conversation: ConversationId,
        round: u8,
    },
    Decision {
        conversation: ConversationId,
        action: BotDecisionAction,
        session_id: Option<SessionId>,
        reason: Option<String>,
    },
    Reply {
        conversation: ConversationId,
        text: String,
    },
    Dispatched {
        conversation: ConversationId,
        session_id: SessionId,
        text: String,
        binding_saved: bool,
    },
    Ignored {
        conversation: ConversationId,
    },
    MemoryWritten {
        conversation: ConversationId,
        fact_id: MemoryId,
        text: String,
    },
    Failed {
        conversation: ConversationId,
        message: String,
        retryable: bool,
    },
}

impl BotEvent {
    #[must_use]
    pub fn conversation(&self) -> &ConversationId {
        match self {
            Self::Accepted { conversation, .. }
            | Self::Message { conversation, .. }
            | Self::Thinking { conversation, .. }
            | Self::Decision { conversation, .. }
            | Self::Reply { conversation, .. }
            | Self::Dispatched { conversation, .. }
            | Self::Ignored { conversation }
            | Self::MemoryWritten { conversation, .. }
            | Self::Failed { conversation, .. } => conversation,
        }
    }
}

/// Bot 事件广播。
#[derive(Clone, Debug)]
pub struct BotBus {
    tx: broadcast::Sender<BotEvent>,
}

impl Default for BotBus {
    fn default() -> Self {
        let (tx, _) = broadcast::channel(256);
        Self { tx }
    }
}

impl BotBus {
    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<BotEvent> {
        self.tx.subscribe()
    }

    pub fn publish(&self, event: BotEvent) -> bool {
        self.tx.send(event).is_ok()
    }

    #[must_use]
    pub fn subscriber_count(&self) -> usize {
        self.tx.receiver_count()
    }
}
