//! Profile Bot actor：每个 `(bot_id, thread_id)` 一个 mailbox，turn 串行。
//! 负责 Accepted/队列/单 active、启动 worker、stop/派生取消。
//! 不持有 Session transcript；消息历史在 ConversationStore，事件在 ProfileBotBus。

use std::collections::VecDeque;
use std::sync::Arc;

use kameo::actor::{Actor, ActorRef};
use kameo::message::{Context, Message};
use openbot_core::{
    BotId, BotProfile, BotTurnId, CancelReason, ClientMsgId, Clock, ConversationId, SessionId,
};
use openbot_memory::SharedMemoryStore;
use openbot_model::ModelProvider;
use openbot_store::{ConversationStore, SharedBotRegistry};
use tokio_util::sync::CancellationToken;

use super::bus::{ProfileBotBus, ProfileBotEvent};
use super::chain::ChainEnvelope;
use super::messages::{
    Accepted, ActorConfig, Derived, DerivedBotTurn, Ingest, IngestReply, ParentStopped, Rejected,
    Stop, StopReply, WorkerDone,
};
use super::tools::BotMessenger;
use super::worker::{ProfileBotRuntime, run_turn};
use crate::bot::services::BotServices;

/// Profile Bot actor 启动参数。
pub struct ProfileBotInit {
    pub profile: Arc<BotProfile>,
    pub thread_id: ConversationId,
    pub provider: Arc<dyn ModelProvider>,
    pub conversations: Arc<dyn ConversationStore>,
    pub memory: SharedMemoryStore,
    pub registry: Option<SharedBotRegistry>,
    pub services: Arc<dyn BotServices>,
    pub messenger: Arc<dyn BotMessenger>,
    pub bus: ProfileBotBus,
    pub clock: Arc<dyn Clock>,
    pub config: ActorConfig,
}

struct QueuedIngest {
    turn_id: BotTurnId,
    client_msg_id: ClientMsgId,
    text: String,
    envelope: ChainEnvelope,
}

struct ActiveTurn {
    turn_id: BotTurnId,
    cancel: CancellationToken,
    derived_sessions: Vec<SessionId>,
    derived_bot_turns: Vec<DerivedBotTurn>,
}

/// Profile Bot actor。
pub struct ProfileBotActor {
    profile: Arc<BotProfile>,
    thread_id: ConversationId,
    provider: Arc<dyn ModelProvider>,
    conversations: Arc<dyn ConversationStore>,
    memory: SharedMemoryStore,
    registry: Option<SharedBotRegistry>,
    services: Arc<dyn BotServices>,
    messenger: Arc<dyn BotMessenger>,
    bus: ProfileBotBus,
    clock: Arc<dyn Clock>,
    config: ActorConfig,
    queue: VecDeque<QueuedIngest>,
    active: Option<ActiveTurn>,
    self_ref: ActorRef<Self>,
}

impl Actor for ProfileBotActor {
    type Args = ProfileBotInit;
    type Error = std::convert::Infallible;

    async fn on_start(init: Self::Args, actor_ref: ActorRef<Self>) -> Result<Self, Self::Error> {
        Ok(Self {
            profile: init.profile,
            thread_id: init.thread_id,
            provider: init.provider,
            conversations: init.conversations,
            memory: init.memory,
            registry: init.registry,
            services: init.services,
            messenger: init.messenger,
            bus: init.bus,
            clock: init.clock,
            config: init.config,
            queue: VecDeque::new(),
            active: None,
            self_ref: actor_ref,
        })
    }

    async fn on_stop(
        &mut self,
        _actor_ref: kameo::actor::WeakActorRef<Self>,
        _reason: kameo::error::ActorStopReason,
    ) -> Result<(), Self::Error> {
        if let Some(active) = &self.active {
            active.cancel.cancel();
        }
        Ok(())
    }
}

impl Message<Ingest> for ProfileBotActor {
    type Reply = IngestReply;

    async fn handle(&mut self, msg: Ingest, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        let text = msg.text.trim();
        if text.is_empty() {
            return IngestReply {
                result: Err(Rejected::EmptyInput),
            };
        }
        if self.queue.len() >= self.config.max_queue_depth {
            return IngestReply {
                result: Err(Rejected::QueueFull {
                    limit: self.config.max_queue_depth,
                }),
            };
        }
        let client_msg_id = msg.client_msg_id.unwrap_or_else(ClientMsgId::generate);
        let turn_id = BotTurnId::generate();
        let now_ms = self.clock.now_ms();
        let envelope = msg
            .envelope
            .unwrap_or_else(|| ChainEnvelope::root(turn_id.clone(), now_ms, &self.profile.budgets));
        if let Err(error) = envelope.validate(now_ms, &self.profile.budgets) {
            return IngestReply {
                result: Err(Rejected::ChainLimit(error.to_string())),
            };
        }
        self.queue.push_back(QueuedIngest {
            turn_id: turn_id.clone(),
            client_msg_id: client_msg_id.clone(),
            text: text.to_owned(),
            envelope,
        });
        let queue_position = self.queue.len();
        let _ = self.bus.publish(ProfileBotEvent::Accepted {
            bot_id: self.profile.id.clone(),
            thread_id: self.thread_id.clone(),
            client_msg_id: client_msg_id.clone(),
            turn_id: turn_id.clone(),
            queue_position,
        });
        self.start_next();
        IngestReply {
            result: Ok(Accepted {
                bot_id: self.profile.id.clone(),
                thread_id: self.thread_id.clone(),
                client_msg_id,
                turn_id,
                queue_position,
            }),
        }
    }
}

impl Message<Stop> for ProfileBotActor {
    type Reply = StopReply;

    async fn handle(&mut self, msg: Stop, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        if let Some(active) = &self.active
            && msg
                .turn_id
                .as_ref()
                .is_none_or(|turn_id| turn_id == &active.turn_id)
        {
            let turn_id = active.turn_id.clone();
            active.cancel.cancel();
            let sessions = if msg.stop_derived_sessions {
                active.derived_sessions.clone()
            } else {
                Vec::new()
            };
            let derived_bot_turns = active.derived_bot_turns.clone();
            let _ = self.bus.publish(ProfileBotEvent::Stopped {
                bot_id: self.profile.id.clone(),
                thread_id: self.thread_id.clone(),
                turn_id: turn_id.clone(),
                reason: if msg.stop_derived_sessions {
                    "stopped with derived sessions".to_owned()
                } else {
                    "stopped".to_owned()
                },
            });
            if !sessions.is_empty() {
                let services = self.services.clone();
                tokio::spawn(async move {
                    for session_id in sessions {
                        let _ = services.cancel(&session_id, CancelReason::User).await;
                    }
                });
            }
            if !derived_bot_turns.is_empty() {
                let messenger = self.messenger.clone();
                let parent_turn_id = turn_id.clone();
                tokio::spawn(async move {
                    for derived in derived_bot_turns {
                        let _ = messenger
                            .notify_parent_stopped(
                                derived.bot_id,
                                derived.thread_id,
                                derived.turn_id,
                                parent_turn_id.clone(),
                            )
                            .await;
                    }
                });
            }
            return StopReply {
                stopped: Some(turn_id),
            };
        }

        if let Some(turn_id) = &msg.turn_id
            && let Some(index) = self.queue.iter().position(|item| &item.turn_id == turn_id)
        {
            self.queue.remove(index);
            let _ = self.bus.publish(ProfileBotEvent::Stopped {
                bot_id: self.profile.id.clone(),
                thread_id: self.thread_id.clone(),
                turn_id: turn_id.clone(),
                reason: "stopped while queued".to_owned(),
            });
            return StopReply {
                stopped: Some(turn_id.clone()),
            };
        }
        StopReply { stopped: None }
    }
}

impl Message<Derived> for ProfileBotActor {
    type Reply = ();

    async fn handle(&mut self, msg: Derived, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        if let Some(active) = &mut self.active
            && active.turn_id == msg.turn_id
            && !active.derived_sessions.contains(&msg.session_id)
        {
            active.derived_sessions.push(msg.session_id);
        }
    }
}

impl Message<DerivedBotTurn> for ProfileBotActor {
    type Reply = ();

    async fn handle(
        &mut self,
        msg: DerivedBotTurn,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        if let Some(active) = &mut self.active
            && active.turn_id == msg.parent_turn_id
            && !active
                .derived_bot_turns
                .iter()
                .any(|derived| derived.turn_id == msg.turn_id)
        {
            active.derived_bot_turns.push(msg);
        }
    }
}

impl Message<ParentStopped> for ProfileBotActor {
    type Reply = ();

    async fn handle(
        &mut self,
        msg: ParentStopped,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        let _ = self.bus.publish(ProfileBotEvent::ParentStopped {
            bot_id: self.profile.id.clone(),
            thread_id: self.thread_id.clone(),
            turn_id: msg.turn_id,
            parent_turn_id: msg.parent_turn_id,
        });
    }
}

impl Message<WorkerDone> for ProfileBotActor {
    type Reply = ();

    async fn handle(
        &mut self,
        msg: WorkerDone,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        if let Some(active) = &self.active
            && active.turn_id == msg.turn_id
        {
            self.active = None;
        }
        self.start_next();
    }
}

impl ProfileBotActor {
    fn start_next(&mut self) {
        if self.active.is_some() {
            return;
        }
        let Some(queued) = self.queue.pop_front() else {
            return;
        };
        let cancel = CancellationToken::new();
        self.active = Some(ActiveTurn {
            turn_id: queued.turn_id.clone(),
            cancel: cancel.clone(),
            derived_sessions: Vec::new(),
            derived_bot_turns: Vec::new(),
        });
        let runtime = ProfileBotRuntime {
            profile: self.profile.clone(),
            thread_id: self.thread_id.clone(),
            turn_id: queued.turn_id.clone(),
            envelope: queued.envelope,
            provider: self.provider.clone(),
            conversations: self.conversations.clone(),
            memory: self.memory.clone(),
            registry: self.registry.clone(),
            services: self.services.clone(),
            messenger: self.messenger.clone(),
            bus: self.bus.clone(),
            clock: self.clock.clone(),
            actor: self.self_ref.clone(),
        };
        let actor = self.self_ref.clone();
        let bus = self.bus.clone();
        let bot_id = self.profile.id.clone();
        let thread_id = self.thread_id.clone();
        let turn_id = queued.turn_id.clone();
        let handle = tokio::spawn(async move {
            run_turn(
                runtime,
                queued.turn_id,
                queued.client_msg_id,
                queued.text,
                cancel,
            )
            .await;
        });
        tokio::spawn(async move {
            if let Err(error) = handle.await {
                let _ = bus.publish(ProfileBotEvent::Failed {
                    bot_id,
                    thread_id,
                    turn_id: turn_id.clone(),
                    message: format!("bot worker panicked: {error}"),
                    retryable: false,
                });
            }
            let _ = actor.tell(WorkerDone { turn_id }).await;
        });
    }

    #[must_use]
    pub fn bot_id(&self) -> &BotId {
        &self.profile.id
    }

    #[must_use]
    pub fn thread_id(&self) -> &ConversationId {
        &self.thread_id
    }

    #[must_use]
    pub fn is_active(&self) -> bool {
        self.active.is_some()
    }

    #[must_use]
    pub fn queue_len(&self) -> usize {
        self.queue.len()
    }
}

#[cfg(test)]
#[path = "actor_test.rs"]
mod tests;
