//! BotActor：每 conversation 一个，mailbox 串行，路由 task 不占 actor。
//! 负责 Accepted/队列/单 active、启动 worker、显式 Bind/Unbind。
//! 不持有 Session 历史；上下文从 conversation store + binding store 重建。

use std::collections::VecDeque;
use std::sync::Arc;

use kameo::actor::{Actor, ActorRef};
use kameo::message::{Context, Message};
use openbot_core::{BotSpec, ClientMsgId, Clock, ConversationId};
use openbot_memory::MemoryStore;
use openbot_store::{Binding, BindingStore, ConversationStore};

use super::bus::{BotBus, BotEvent};
use super::messages::{
    BindSession, BotAccepted, BotActorConfig, BotIngestReply, BotRejected, Ingest, Unbind,
};
use super::services::BotServices;
use super::worker::{BotRuntime, run_turn};
use crate::agent::ProviderResolver;

/// BotActor 启动参数。
pub struct BotInit {
    pub spec: Arc<BotSpec>,
    pub providers: Arc<dyn ProviderResolver>,
    pub conversation: ConversationId,
    pub services: Arc<dyn BotServices>,
    pub bindings: Arc<dyn BindingStore>,
    pub conversations: Arc<dyn ConversationStore>,
    pub memory: Arc<dyn MemoryStore>,
    pub bus: BotBus,
    pub clock: Arc<dyn Clock>,
    pub config: BotActorConfig,
}

struct QueuedIngest {
    client_msg_id: ClientMsgId,
    text: String,
    target_session: Option<openbot_core::SessionId>,
}

/// Bot 的 actor 状态。
pub struct BotActor {
    spec: Arc<BotSpec>,
    providers: Arc<dyn ProviderResolver>,
    conversation: ConversationId,
    services: Arc<dyn BotServices>,
    bindings: Arc<dyn BindingStore>,
    conversations: Arc<dyn ConversationStore>,
    memory: Arc<dyn MemoryStore>,
    bus: BotBus,
    clock: Arc<dyn Clock>,
    config: BotActorConfig,
    queue: VecDeque<QueuedIngest>,
    active: bool,
    self_ref: ActorRef<Self>,
}

impl Actor for BotActor {
    type Args = BotInit;
    type Error = std::convert::Infallible;

    async fn on_start(init: Self::Args, actor_ref: ActorRef<Self>) -> Result<Self, Self::Error> {
        Ok(Self {
            spec: init.spec,
            providers: init.providers,
            conversation: init.conversation,
            services: init.services,
            bindings: init.bindings,
            conversations: init.conversations,
            memory: init.memory,
            bus: init.bus,
            clock: init.clock,
            config: init.config,
            queue: VecDeque::new(),
            active: false,
            self_ref: actor_ref,
        })
    }
}

/// worker 结束回报；actor 只负责启动下一条。
pub struct BotTurnDone {
    pub conversation: ConversationId,
}

impl Message<BotTurnDone> for BotActor {
    type Reply = ();

    async fn handle(
        &mut self,
        msg: BotTurnDone,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        if msg.conversation != self.conversation {
            return;
        }
        self.active = false;
        self.start_next();
    }
}

impl Message<Ingest> for BotActor {
    type Reply = BotIngestReply;

    async fn handle(&mut self, msg: Ingest, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        let text = msg.text.trim();
        if text.is_empty() {
            return BotIngestReply {
                result: Err(BotRejected::EmptyInput),
            };
        }
        if self.queue.len() >= self.config.max_queue_depth {
            return BotIngestReply {
                result: Err(BotRejected::QueueFull {
                    limit: self.config.max_queue_depth,
                }),
            };
        }
        let client_msg_id = msg.client_msg_id.unwrap_or_else(ClientMsgId::generate);
        self.queue.push_back(QueuedIngest {
            client_msg_id: client_msg_id.clone(),
            text: text.to_owned(),
            target_session: msg.target_session,
        });
        let position = self.queue.len();
        let _ = self.bus.publish(BotEvent::Accepted {
            conversation: self.conversation.clone(),
            client_msg_id: client_msg_id.clone(),
            queue_position: position,
        });
        self.start_next();
        BotIngestReply {
            result: Ok(BotAccepted {
                conversation: self.conversation.clone(),
                client_msg_id,
                queue_position: position,
            }),
        }
    }
}

impl Message<BindSession> for BotActor {
    type Reply = ();

    async fn handle(
        &mut self,
        msg: BindSession,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        let now = self.clock.now_ms();
        let binding = Binding {
            conversation: self.conversation.clone(),
            session_id: msg.session_id,
            updated_at_ms: now,
            expires_at_ms: now.saturating_add(self.spec.binding_ttl_ms),
        };
        let store = self.bindings.clone();
        tokio::spawn(async move {
            if let Err(error) = store.put(&binding).await {
                tracing::error!(%error, "failed to persist bot binding");
            }
        });
    }
}

impl Message<Unbind> for BotActor {
    type Reply = ();

    async fn handle(&mut self, _msg: Unbind, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        let store = self.bindings.clone();
        let conversation = self.conversation.clone();
        tokio::spawn(async move {
            if let Err(error) = store.remove(&conversation).await {
                tracing::error!(%error, "failed to remove bot binding");
            }
        });
    }
}

impl BotActor {
    fn start_next(&mut self) {
        if self.active {
            return;
        }
        let Some(queued) = self.queue.pop_front() else {
            return;
        };
        self.active = true;
        let runtime = BotRuntime {
            spec: self.spec.clone(),
            providers: self.providers.clone(),
            conversation: self.conversation.clone(),
            services: self.services.clone(),
            bindings: self.bindings.clone(),
            conversations: self.conversations.clone(),
            memory: self.memory.clone(),
            bus: self.bus.clone(),
            clock: self.clock.clone(),
        };
        let actor = self.self_ref.clone();
        let conversation = self.conversation.clone();
        let bus = self.bus.clone();
        let handle = tokio::spawn(async move {
            run_turn(
                runtime,
                queued.client_msg_id,
                queued.text,
                queued.target_session,
            )
            .await;
        });
        tokio::spawn(async move {
            if let Err(error) = handle.await {
                let _ = bus.publish(BotEvent::Failed {
                    conversation: conversation.clone(),
                    message: format!("bot worker panicked: {error}"),
                    retryable: false,
                });
            }
            let _ = actor.tell(BotTurnDone { conversation }).await;
        });
    }

    #[must_use]
    pub fn conversation(&self) -> &ConversationId {
        &self.conversation
    }

    #[must_use]
    pub fn is_active(&self) -> bool {
        self.active
    }

    #[must_use]
    pub fn queue_len(&self) -> usize {
        self.queue.len()
    }

    #[must_use]
    pub fn binding_ttl_ms(&self) -> u64 {
        self.spec.binding_ttl_ms
    }
}

#[cfg(test)]
#[path = "actor_test.rs"]
mod tests;
