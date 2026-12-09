use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use kameo::actor::Spawn;
use openbot_core::{
    AgentId, AgentRef, BotId, BotLevel, BotProfile, BotScope, BotTurnId, BotVisibility,
    ConversationId, DiscoveryCard, SessionId, SessionOwner, SessionSpec, SessionStatus,
    SessionTemplate, TurnId,
};
use openbot_memory::{MemoryScope, MemoryStore, MemoryStoreMemory};
use openbot_model::ModelToolCall;
use openbot_store::{BotRegistry, InMemoryBotRegistry, MemoryConversationStore, SharedBotRegistry};
use openbot_testkit::fake_model::{
    FakeExchange, FakeModelProvider, fake_capabilities, response_with_text,
    response_with_tool_calls,
};
use tokio::sync::broadcast;

use super::*;
use crate::bot::profile::ParentStopped;
use crate::bot::profile::chain::ChainEnvelope;
use crate::bot::profile::tools::BotMessenger;
use crate::bot::services::{BotServiceError, BotServices, BotSession};
use crate::session::{Accepted as SessionAccepted, EnqueueTurn};

fn profile() -> Arc<BotProfile> {
    Arc::new(BotProfile::new(
        BotId::from_string("bot_1"),
        1,
        "Researcher",
        "You are a careful researcher.",
        DiscoveryCard::new("A careful researcher.").expect("card"),
        BotLevel::new(1),
        BotVisibility::Public,
        BotScope::default_scope(),
        AgentRef::new(AgentId::from_string("coder"), 1),
        SessionTemplate::new(PathBuf::from("/tmp/ws")),
    ))
}

#[derive(Default)]
struct FakeServices {
    sessions: Mutex<Vec<BotSession>>,
}

#[async_trait]
impl BotServices for FakeServices {
    async fn list_sessions(&self) -> Result<Vec<BotSession>, BotServiceError> {
        Ok(self.sessions.lock().expect("sessions").clone())
    }

    async fn ensure_session(&self, spec: SessionSpec) -> Result<BotSession, BotServiceError> {
        Ok(BotSession {
            session_id: SessionId::generate(),
            agent: spec.agent,
            status: SessionStatus::Active,
            cwd: spec.cwd,
            created_at_ms: 0,
            owner: spec.owner,
        })
    }

    async fn list_owned_sessions(
        &self,
        bot_id: &BotId,
    ) -> Result<Vec<BotSession>, BotServiceError> {
        Ok(self
            .sessions
            .lock()
            .expect("sessions")
            .iter()
            .filter(|session| {
                session.owner
                    == SessionOwner::Bot {
                        bot_id: bot_id.clone(),
                    }
            })
            .cloned()
            .collect())
    }

    async fn dispatch_owned(
        &self,
        _bot_id: &BotId,
        session_id: &SessionId,
        turn: EnqueueTurn,
    ) -> Result<SessionAccepted, BotServiceError> {
        self.dispatch(session_id, turn).await
    }

    async fn dispatch(
        &self,
        _session_id: &SessionId,
        turn: EnqueueTurn,
    ) -> Result<SessionAccepted, BotServiceError> {
        Ok(SessionAccepted {
            turn_id: TurnId::generate(),
            client_msg_id: turn.client_msg_id,
            queue_position: 0,
        })
    }
}

struct NoopMessenger;

#[async_trait]
impl BotMessenger for NoopMessenger {
    async fn send_message(
        &self,
        _sender: Arc<BotProfile>,
        _target: Arc<BotProfile>,
        _thread_id: ConversationId,
        _text: String,
        _envelope: crate::bot::profile::chain::ChainEnvelope,
    ) -> Result<crate::bot::profile::tools::BotMessageReceipt, String> {
        Err("not used in this test".to_owned())
    }

    async fn notify_parent_stopped(
        &self,
        _bot_id: BotId,
        _thread_id: ConversationId,
        _turn_id: BotTurnId,
        _parent_turn_id: BotTurnId,
    ) -> Result<(), String> {
        Ok(())
    }
}

#[derive(Default)]
struct RecordingMessenger {
    sent: Mutex<Vec<(BotId, String)>>,
    notified: Mutex<Vec<(BotId, BotTurnId, BotTurnId)>>,
}

#[async_trait]
impl BotMessenger for RecordingMessenger {
    async fn send_message(
        &self,
        _sender: Arc<BotProfile>,
        target: Arc<BotProfile>,
        thread_id: ConversationId,
        text: String,
        _envelope: crate::bot::profile::chain::ChainEnvelope,
    ) -> Result<crate::bot::profile::tools::BotMessageReceipt, String> {
        self.sent
            .lock()
            .expect("sent")
            .push((target.id.clone(), text));
        Ok(crate::bot::profile::tools::BotMessageReceipt {
            thread_id,
            turn_id: BotTurnId::generate(),
        })
    }

    async fn notify_parent_stopped(
        &self,
        bot_id: BotId,
        _thread_id: ConversationId,
        turn_id: BotTurnId,
        parent_turn_id: BotTurnId,
    ) -> Result<(), String> {
        self.notified
            .lock()
            .expect("notified")
            .push((bot_id, turn_id, parent_turn_id));
        Ok(())
    }
}

fn init(
    exchanges: Vec<FakeExchange>,
) -> (
    ProfileBotInit,
    Arc<ProfileBotBus>,
    Arc<MemoryConversationStore>,
) {
    init_with(
        exchanges,
        Arc::new(NoopMessenger),
        None,
        Arc::new(MemoryStoreMemory::new()),
    )
}

fn init_with(
    exchanges: Vec<FakeExchange>,
    messenger: Arc<dyn BotMessenger>,
    registry: Option<SharedBotRegistry>,
    memory: Arc<MemoryStoreMemory>,
) -> (
    ProfileBotInit,
    Arc<ProfileBotBus>,
    Arc<MemoryConversationStore>,
) {
    let provider = Arc::new(FakeModelProvider::new(fake_capabilities(), exchanges));
    let mut providers = crate::agent::StaticProviderResolver::new();
    providers.register("fake", "fake-model", provider);
    let conversations = Arc::new(MemoryConversationStore::new());
    let bus = Arc::new(ProfileBotBus::default());
    (
        ProfileBotInit {
            profile: profile(),
            thread_id: ConversationId::from_string("thread_1"),
            model: ModelRef::new("fake", "fake-model"),
            providers: Arc::new(providers),
            conversations: conversations.clone(),
            memory,
            chain: Arc::new(crate::bot::profile::chain::ChainLedger::new()),
            thread_log: Arc::new(openbot_store::MemoryBotThreadLog::new()),
            registry,
            services: Arc::new(FakeServices::default()),
            messenger,
            bus: (*bus).clone(),
            clock: Arc::new(openbot_core::SystemClock),
            config: ActorConfig::default(),
        },
        bus,
        conversations,
    )
}

async fn next_until(
    rx: &mut broadcast::Receiver<ProfileBotEvent>,
    pred: impl Fn(&ProfileBotEvent) -> bool,
) -> Vec<ProfileBotEvent> {
    let future = async {
        let mut events = Vec::new();
        loop {
            let event = rx.recv().await.expect("event");
            let matched = pred(&event);
            events.push(event);
            if matched {
                return events;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(5), future)
        .await
        .expect("event timeout")
}

#[tokio::test]
async fn text_turn_appends_messages_and_replies() {
    let (init, bus, conversations) =
        init(vec![FakeExchange::completed(response_with_text("hello"))]);
    let actor = ProfileBotActor::spawn(init);
    let mut rx = bus.subscribe();
    let reply = actor.ask(Ingest::text("hi")).await.expect("ingest");
    assert!(reply.result.is_ok());
    let events = next_until(&mut rx, |event| {
        matches!(event, ProfileBotEvent::Reply { .. })
    })
    .await;
    assert!(events.iter().any(|event| matches!(
        event,
        ProfileBotEvent::Reply { text, .. } if text == "hello"
    )));
    let messages = conversations
        .recent(&ConversationId::from_string("thread_1"), 10)
        .await
        .expect("messages");
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0].role, openbot_store::ConversationRole::User);
    assert_eq!(messages[1].role, openbot_store::ConversationRole::Bot);
}

#[tokio::test]
async fn bot_authored_messages_are_not_memorized() {
    let memory = Arc::new(MemoryStoreMemory::new());
    let (init, bus, _conversations) = init_with(
        vec![FakeExchange::completed(response_with_text("ok"))],
        Arc::new(NoopMessenger),
        None,
        memory.clone(),
    );
    let budget = init.profile.budgets;
    let actor = ProfileBotActor::spawn(init);
    let mut rx = bus.subscribe();
    let mut envelope = ChainEnvelope::root(BotTurnId::generate(), 0, &budget);
    envelope.parent_turn_id = Some(BotTurnId::generate());
    envelope.deadline_ms = u64::MAX;

    let reply = actor
        .ask(Ingest::text("以后都用中文回答").with_envelope(envelope))
        .await
        .expect("ingest");
    assert!(reply.result.is_ok());
    let _ = next_until(&mut rx, |event| {
        matches!(event, ProfileBotEvent::Reply { .. })
    })
    .await;

    let facts = memory
        .list(
            &MemoryScope::Bot {
                bot: BotId::from_string("bot_1"),
            },
            10,
        )
        .await
        .expect("list");
    assert!(
        facts.is_empty(),
        "Bot-to-bot 文本不能被写成 durable 偏好: {facts:?}"
    );
}

#[tokio::test]
async fn tool_call_executes_and_feeds_result_back() {
    let call = ModelToolCall {
        id: "call_1".to_owned(),
        name: "session_search".to_owned(),
        arguments: "{}".to_owned(),
    };
    let (init, bus, _conversations) = init(vec![
        FakeExchange::completed(response_with_tool_calls(vec![call])),
        FakeExchange::completed(response_with_text("done")),
    ]);
    let actor = ProfileBotActor::spawn(init);
    let mut rx = bus.subscribe();
    actor
        .ask(Ingest::text("find a session"))
        .await
        .expect("ingest");
    let events = next_until(&mut rx, |event| {
        matches!(event, ProfileBotEvent::Reply { .. })
    })
    .await;
    assert!(events.iter().any(|event| matches!(
        event,
        ProfileBotEvent::ToolCall { name, .. } if name == "session_search"
    )));
    assert!(events.iter().any(|event| matches!(
        event,
        ProfileBotEvent::ToolResult { name, .. } if name == "session_search"
    )));
    assert!(events.iter().any(|event| matches!(
        event,
        ProfileBotEvent::Reply { text, .. } if text == "done"
    )));
}

#[tokio::test]
async fn stop_cancels_active_turn() {
    let (init, bus, _conversations) = init(vec![FakeExchange::Hang]);
    let actor = ProfileBotActor::spawn(init);
    let mut rx = bus.subscribe();
    let accepted = actor.ask(Ingest::text("hang")).await.expect("ingest");
    let turn_id = accepted.result.expect("accepted").turn_id;
    let _ = next_until(&mut rx, |event| {
        matches!(event, ProfileBotEvent::Thinking { .. })
    })
    .await;
    let reply = actor
        .ask(Stop {
            turn_id: Some(turn_id.clone()),
            stop_derived_sessions: true,
        })
        .await
        .expect("stop");
    assert_eq!(reply.stopped, Some(turn_id.clone()));
    let events = next_until(&mut rx, |event| {
        matches!(event, ProfileBotEvent::Stopped { .. })
    })
    .await;
    assert!(events.iter().any(|event| matches!(
        event,
        ProfileBotEvent::Stopped { turn_id: stopped, .. } if stopped == &turn_id
    )));
}

#[tokio::test]
async fn stop_publishes_exactly_one_terminal_event() {
    let (init, bus, _conversations) = init(vec![FakeExchange::Hang]);
    let log = init.thread_log.clone();
    let thread_id = init.thread_id.clone();
    let actor = ProfileBotActor::spawn(init);
    let mut rx = bus.subscribe();
    let accepted = actor.ask(Ingest::text("hang")).await.expect("ingest");
    let turn_id = accepted.result.expect("accepted").turn_id;
    let _ = next_until(&mut rx, |event| {
        matches!(event, ProfileBotEvent::Thinking { .. })
    })
    .await;
    actor
        .ask(Stop {
            turn_id: Some(turn_id.clone()),
            stop_derived_sessions: false,
        })
        .await
        .expect("stop");
    tokio::time::sleep(Duration::from_millis(50)).await;
    let mut stopped = 0;
    while let Ok(event) = rx.try_recv() {
        if matches!(
            event,
            ProfileBotEvent::Stopped { turn_id: id, .. } if id == turn_id
        ) {
            stopped += 1;
        }
    }
    assert_eq!(stopped, 1, "terminal event must be written once");

    let events = log.recent(&thread_id, 50).await.expect("log");
    let terminal = events
        .iter()
        .filter(|event| {
            matches!(
                event.kind,
                BotThreadEventKind::TurnStopped { .. }
                    | BotThreadEventKind::TurnFailed { .. }
                    | BotThreadEventKind::TurnCompleted { .. }
            )
        })
        .count();
    assert_eq!(terminal, 1, "durable terminal must be written once");
    assert!(
        events
            .iter()
            .any(|event| matches!(event.kind, BotThreadEventKind::TurnStopped { .. })),
        "{events:?}"
    );
}

#[tokio::test]
async fn stopping_actor_marks_queued_turns_stopped() {
    let (init, bus, _conversations) = init(vec![FakeExchange::Hang]);
    let actor = ProfileBotActor::spawn(init);
    let mut rx = bus.subscribe();
    let first = actor.ask(Ingest::text("first")).await.expect("first");
    let first_turn = first.result.expect("accepted").turn_id;
    let _ = next_until(&mut rx, |event| {
        matches!(event, ProfileBotEvent::Thinking { .. })
    })
    .await;
    let second = actor.ask(Ingest::text("second")).await.expect("second");
    let second_turn = second.result.expect("accepted").turn_id;
    actor.stop_gracefully().await.expect("stop actor");
    tokio::time::sleep(Duration::from_millis(50)).await;
    let mut stopped = Vec::new();
    while let Ok(event) = rx.try_recv() {
        if let ProfileBotEvent::Stopped { turn_id, .. } = event {
            stopped.push(turn_id);
        }
    }
    assert!(
        stopped.contains(&first_turn),
        "active turn must be terminated on shutdown"
    );
    assert!(
        stopped.contains(&second_turn),
        "queued turn must not disappear on shutdown"
    );
}

#[tokio::test]
async fn expired_chain_envelope_is_rejected_at_ingest() {
    let (init, _bus, _conversations) = init(Vec::new());
    let budget = init.profile.budgets;
    let actor = ProfileBotActor::spawn(init);
    let turn_id = BotTurnId::generate();
    let mut envelope = ChainEnvelope::root(turn_id, 0, &budget);
    envelope.deadline_ms = 1;
    let reply = actor
        .ask(Ingest::text("too late").with_envelope(envelope))
        .await
        .expect("ingest");
    assert!(matches!(
        reply.result,
        Err(Rejected::ChainLimit(message)) if message.contains("deadline")
    ));
}

#[tokio::test]
async fn parent_stopped_is_published_without_cancelling() {
    let (init, bus, _conversations) = init(Vec::new());
    let actor = ProfileBotActor::spawn(init);
    let mut rx = bus.subscribe();
    let turn_id = BotTurnId::generate();
    let parent_turn_id = BotTurnId::generate();
    actor
        .tell(ParentStopped {
            turn_id: turn_id.clone(),
            parent_turn_id: parent_turn_id.clone(),
        })
        .await
        .expect("tell");
    let events = next_until(&mut rx, |event| {
        matches!(event, ProfileBotEvent::ParentStopped { .. })
    })
    .await;
    assert!(events.iter().any(|event| matches!(
        event,
        ProfileBotEvent::ParentStopped { turn_id: child, parent_turn_id: parent, .. }
            if child == &turn_id && parent == &parent_turn_id
    )));
}

#[tokio::test]
async fn stop_notifies_derived_bot_turn_with_parent_stopped() {
    let registry = Arc::new(InMemoryBotRegistry::new());
    let peer = BotProfile::new(
        BotId::from_string("peer"),
        1,
        "Peer",
        "peer soul",
        DiscoveryCard::new("peer card").expect("card"),
        BotLevel::new(1),
        BotVisibility::Public,
        BotScope::default_scope(),
        AgentRef::new(AgentId::from_string("coder"), 1),
        SessionTemplate::new(PathBuf::from("/tmp/ws")),
    );
    registry.register(peer).await.expect("peer");
    let registry_trait: SharedBotRegistry = registry;
    let messenger = Arc::new(RecordingMessenger::default());
    let call = ModelToolCall {
        id: "call_1".to_owned(),
        name: "send_bot_message".to_owned(),
        arguments: serde_json::json!({
            "target_bot_id": "peer",
            "text": "hello peer"
        })
        .to_string(),
    };
    let (init, bus, _conversations) = init_with(
        vec![
            FakeExchange::completed(response_with_tool_calls(vec![call])),
            FakeExchange::Hang,
        ],
        messenger.clone(),
        Some(registry_trait),
        Arc::new(MemoryStoreMemory::new()),
    );
    let actor = ProfileBotActor::spawn(init);
    let mut rx = bus.subscribe();
    let accepted = actor.ask(Ingest::text("send it")).await.expect("ingest");
    let parent_turn_id = accepted.result.expect("accepted").turn_id;
    let _ = next_until(&mut rx, |event| {
        matches!(event, ProfileBotEvent::ToolResult { .. })
    })
    .await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    actor
        .ask(Stop {
            turn_id: Some(parent_turn_id.clone()),
            stop_derived_sessions: true,
        })
        .await
        .expect("stop");

    for _ in 0..50 {
        if !messenger.notified.lock().expect("notified").is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let notified = messenger.notified.lock().expect("notified").clone();
    assert_eq!(notified.len(), 1, "{notified:?}");
    assert_eq!(notified[0].0.as_str(), "peer");
    assert_eq!(notified[0].2, parent_turn_id);
}
