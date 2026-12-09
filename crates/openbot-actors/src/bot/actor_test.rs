use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use kameo::actor::{ActorRef, Spawn};
use openbot_core::{
    AgentId, AgentRef, BotId, BotSpec, ConversationId, ModelRef, PromptPlan, SessionId,
    SessionOwner, SessionSpec, SessionStatus,
};
use openbot_memory::{FileMemoryStore, MemoryScope, MemoryStore, MemoryStoreMemory};
use openbot_store::{
    Binding, BindingStore, ConversationStore, FileBindingStore, FileConversationStore,
    MemoryBindingStore, MemoryConversationStore,
};
use openbot_testkit::fake_model::{
    FakeExchange, FakeModelProvider, fake_capabilities, response_with_text,
    response_with_tool_calls,
};
use serde_json::{Value, json};

use crate::bot::{
    BotActor, BotActorConfig, BotBus, BotEvent, BotInit, BotServiceError, BotServices, BotSession,
    Ingest,
};

struct FakeServices {
    sessions: tokio::sync::Mutex<Vec<BotSession>>,
    dispatches: tokio::sync::Mutex<Vec<(SessionId, String)>>,
    ensured: tokio::sync::Mutex<Vec<SessionSpec>>,
    next: AtomicUsize,
}

impl FakeServices {
    fn new(sessions: Vec<BotSession>) -> Self {
        Self {
            sessions: tokio::sync::Mutex::new(sessions),
            dispatches: tokio::sync::Mutex::new(Vec::new()),
            ensured: tokio::sync::Mutex::new(Vec::new()),
            next: AtomicUsize::new(1),
        }
    }

    async fn dispatches(&self) -> Vec<(SessionId, String)> {
        self.dispatches.lock().await.clone()
    }
}

#[async_trait]
impl BotServices for FakeServices {
    async fn list_sessions(&self) -> Result<Vec<BotSession>, BotServiceError> {
        Ok(self.sessions.lock().await.clone())
    }

    async fn ensure_session(&self, spec: SessionSpec) -> Result<BotSession, BotServiceError> {
        self.ensured.lock().await.push(spec.clone());
        let index = self.next.fetch_add(1, Ordering::Relaxed);
        let session = BotSession {
            session_id: SessionId::from_string(format!("sess_created_{index}")),
            agent: spec.agent,
            status: SessionStatus::Idle,
            cwd: spec.cwd,
            created_at_ms: u64::try_from(index).unwrap_or(0),
            owner: spec.owner,
        };
        self.sessions.lock().await.push(session.clone());
        Ok(session)
    }

    async fn dispatch(
        &self,
        session_id: &SessionId,
        turn: crate::session::EnqueueTurn,
    ) -> Result<crate::session::Accepted, BotServiceError> {
        let text = turn
            .input
            .iter()
            .filter_map(|part| match part {
                openbot_model::ContentPart::Text(text) => Some(text.clone()),
                openbot_model::ContentPart::Image(_) => None,
            })
            .collect::<Vec<_>>()
            .join("\n");
        self.dispatches
            .lock()
            .await
            .push((session_id.clone(), text));
        Ok(crate::session::Accepted {
            turn_id: openbot_core::TurnId::generate(),
            client_msg_id: turn.client_msg_id,
            queue_position: 1,
        })
    }

    async fn list_owned_sessions(
        &self,
        bot_id: &BotId,
    ) -> Result<Vec<BotSession>, BotServiceError> {
        Ok(self
            .sessions
            .lock()
            .await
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
        turn: crate::session::EnqueueTurn,
    ) -> Result<crate::session::Accepted, BotServiceError> {
        self.dispatch(session_id, turn).await
    }
}

struct Harness {
    conversation: ConversationId,
    actor: ActorRef<BotActor>,
    bus: BotBus,
    bindings: Arc<MemoryBindingStore>,
    conversations: Arc<MemoryConversationStore>,
    memory: Arc<MemoryStoreMemory>,
    model: Arc<FakeModelProvider>,
    services: Arc<FakeServices>,
}

async fn harness(exchanges: Vec<FakeExchange>, sessions: Vec<BotSession>) -> Harness {
    let bindings = Arc::new(MemoryBindingStore::new());
    let conversations = Arc::new(MemoryConversationStore::new());
    harness_with_stores(exchanges, sessions, bindings, conversations).await
}

async fn harness_with_stores(
    exchanges: Vec<FakeExchange>,
    sessions: Vec<BotSession>,
    bindings: Arc<MemoryBindingStore>,
    conversations: Arc<MemoryConversationStore>,
) -> Harness {
    let model = Arc::new(FakeModelProvider::new(fake_capabilities(), exchanges));
    let services = Arc::new(FakeServices::new(sessions));
    let memory = Arc::new(MemoryStoreMemory::new());
    let conversation = ConversationId::from_string("conv_test");
    let bus = BotBus::default();
    let actor = spawn_bot(
        conversation.clone(),
        model.clone(),
        services.clone(),
        bindings.clone(),
        conversations.clone(),
        memory.clone(),
        bus.clone(),
    );
    Harness {
        conversation,
        actor,
        bus,
        bindings,
        conversations,
        memory,
        model,
        services,
    }
}

fn spawn_bot(
    conversation: ConversationId,
    model: Arc<FakeModelProvider>,
    services: Arc<FakeServices>,
    bindings: Arc<dyn BindingStore>,
    conversations: Arc<dyn ConversationStore>,
    memory: Arc<dyn MemoryStore>,
    bus: BotBus,
) -> ActorRef<BotActor> {
    let spec = Arc::new(BotSpec::new(
        BotId::from_string("router"),
        1,
        ModelRef::new("fake", "fake-model"),
        PromptPlan {
            system: vec!["be a router".to_owned()],
            project_instructions: None,
        },
        AgentRef::new(AgentId::from_string("coder"), 1),
        PathBuf::from("/tmp/ws"),
    ));
    let mut providers = crate::agent::StaticProviderResolver::new();
    providers.register("fake", "fake-model", model);
    BotActor::spawn(BotInit {
        spec,
        providers: Arc::new(providers),
        conversation,
        services,
        bindings,
        conversations,
        memory,
        bus,
        clock: Arc::new(openbot_core::SystemClock),
        config: BotActorConfig::default(),
    })
}

fn session(id: &str) -> BotSession {
    BotSession {
        session_id: SessionId::from_string(id),
        agent: AgentRef::new(AgentId::from_string("coder"), 1),
        status: SessionStatus::Idle,
        cwd: PathBuf::from("/tmp/ws"),
        created_at_ms: 1,
        owner: SessionOwner::User,
    }
}

fn emit(decision: Value) -> FakeExchange {
    FakeExchange::completed(response_with_tool_calls(vec![
        openbot_model::ModelToolCall {
            id: "call_1".to_owned(),
            name: crate::bot::context::DECISION_TOOL.to_owned(),
            arguments: decision.to_string(),
        },
    ]))
}

async fn ingest(harness: &Harness, text: &str) {
    harness.actor.ask(Ingest::text(text)).await.expect("ingest");
}

async fn collect_until<F>(
    rx: &mut tokio::sync::broadcast::Receiver<BotEvent>,
    mut predicate: F,
) -> Vec<BotEvent>
where
    F: FnMut(&BotEvent) -> bool,
{
    let future = async {
        let mut events = Vec::new();
        loop {
            let event = rx.recv().await.expect("bot event");
            let done = predicate(&event);
            events.push(event);
            if done {
                return events;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(5), future)
        .await
        .expect("bot event timeout")
}

#[tokio::test]
async fn ingest_reply_persists_user_and_bot_messages() {
    let harness = harness(
        vec![emit(json!({"action":"reply","text":"你好，我是路由器"}))],
        Vec::new(),
    )
    .await;
    let mut rx = harness.bus.subscribe();
    ingest(&harness, "hello").await;
    let events = collect_until(&mut rx, |event| matches!(event, BotEvent::Reply { .. })).await;
    assert!(
        events
            .iter()
            .any(|event| matches!(event, BotEvent::Decision { .. }))
    );
    let recent = harness
        .conversations
        .recent(&harness.conversation, 10)
        .await
        .expect("recent");
    assert_eq!(recent.len(), 2);
    assert_eq!(recent[0].text, "hello");
    assert_eq!(recent[1].text, "你好，我是路由器");
    assert_eq!(harness.model.requests().len(), 1);
}

#[tokio::test]
async fn dispatch_uses_existing_binding_and_records_binding() {
    let bindings = Arc::new(MemoryBindingStore::new());
    bindings
        .put(&Binding {
            conversation: ConversationId::from_string("conv_test"),
            session_id: SessionId::from_string("sess_existing"),
            updated_at_ms: 1,
            expires_at_ms: u64::MAX,
        })
        .await
        .expect("binding");
    let harness = harness_with_stores(
        vec![emit(json!({
            "action":"dispatch",
            "session_id":"sess_existing",
            "text":"更新 README"
        }))],
        vec![session("sess_existing")],
        bindings,
        Arc::new(MemoryConversationStore::new()),
    )
    .await;
    let mut rx = harness.bus.subscribe();
    ingest(&harness, "请让 coder 更新 README").await;
    let events = collect_until(&mut rx, |event| {
        matches!(event, BotEvent::Dispatched { .. })
    })
    .await;
    let BotEvent::Dispatched {
        session_id,
        binding_saved,
        ..
    } = events.last().expect("dispatched")
    else {
        panic!("expected dispatched");
    };
    assert_eq!(session_id.as_str(), "sess_existing");
    assert!(binding_saved);
    let dispatches = harness.services.dispatches().await;
    assert_eq!(dispatches.len(), 1);
    assert_eq!(dispatches[0].0.as_str(), "sess_existing");
    assert_eq!(dispatches[0].1, "更新 README");
    let request = &harness.model.requests()[0];
    let system = request
        .items
        .iter()
        .filter_map(|item| match item {
            openbot_model::ModelItem::System { text } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(system.contains("sess_existing"));
    assert!(system.contains("Active binding"));
}

#[tokio::test]
async fn ensure_session_creates_binds_and_dispatches() {
    let harness = harness(
        vec![emit(json!({
            "action":"ensure_session",
            "text":"检查仓库结构"
        }))],
        Vec::new(),
    )
    .await;
    let mut rx = harness.bus.subscribe();
    ingest(&harness, "帮我看看仓库").await;
    let events = collect_until(&mut rx, |event| {
        matches!(event, BotEvent::Dispatched { .. })
    })
    .await;
    let BotEvent::Dispatched { session_id, .. } = events.last().expect("dispatched") else {
        panic!("expected dispatched");
    };
    assert_eq!(session_id.as_str(), "sess_created_1");
    let binding = harness
        .bindings
        .get(&harness.conversation)
        .await
        .expect("binding")
        .expect("bound");
    assert_eq!(binding.session_id.as_str(), "sess_created_1");
    assert_eq!(
        harness.services.dispatches().await[0].0.as_str(),
        "sess_created_1"
    );
}

#[tokio::test]
async fn round_limit_is_two_and_falls_back_to_ask() {
    let harness = harness(
        vec![
            FakeExchange::completed(response_with_text("thinking once")),
            FakeExchange::completed(response_with_text("thinking twice")),
            FakeExchange::completed(response_with_text("must not be used")),
        ],
        Vec::new(),
    )
    .await;
    let mut rx = harness.bus.subscribe();
    ingest(&harness, "route me").await;
    let events = collect_until(&mut rx, |event| matches!(event, BotEvent::Reply { .. })).await;
    assert_eq!(
        harness.model.requests().len(),
        2,
        "hard cap is two model rounds"
    );
    assert!(events.iter().any(|event| matches!(
        event,
        BotEvent::Decision {
            action: openbot_core::BotDecisionAction::Ask,
            reason: Some(reason),
            ..
        } if reason.contains("round limit")
    )));
    let recent = harness
        .conversations
        .recent(&harness.conversation, 10)
        .await
        .expect("recent");
    assert_eq!(
        recent.last().expect("bot").role,
        openbot_store::ConversationRole::Bot
    );
    assert!(harness.services.dispatches().await.is_empty());
}

#[tokio::test]
async fn restart_reuses_persisted_binding_and_recent_context() {
    let dir = tempfile::tempdir().expect("tempdir");
    let conversation = ConversationId::from_string("conv_restart");
    let services = Arc::new(FakeServices::new(Vec::new()));
    let bus = BotBus::default();
    let first_model = Arc::new(FakeModelProvider::new(
        fake_capabilities(),
        vec![emit(json!({
            "action":"ensure_session",
            "text":"first task",
            "remember":"用户正在处理 first task"
        }))],
    ));
    let first = spawn_bot(
        conversation.clone(),
        first_model,
        services.clone(),
        Arc::new(FileBindingStore::new(dir.path())),
        Arc::new(FileConversationStore::new(dir.path())),
        Arc::new(FileMemoryStore::new(dir.path())),
        bus.clone(),
    );
    let mut rx = bus.subscribe();
    first
        .ask(Ingest::text("first request"))
        .await
        .expect("first ingest")
        .result
        .expect("first accepted");
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let event = tokio::time::timeout_at(deadline, rx.recv())
            .await
            .expect("first timeout")
            .expect("first event");
        if matches!(event, BotEvent::Dispatched { .. }) {
            break;
        }
    }
    first.stop_gracefully().await.expect("stop first bot");

    let second_model = Arc::new(FakeModelProvider::new(
        fake_capabilities(),
        vec![emit(json!({
            "action":"dispatch",
            "session_id":"sess_created_1",
            "text":"second task"
        }))],
    ));
    let second = spawn_bot(
        conversation.clone(),
        second_model.clone(),
        services.clone(),
        Arc::new(FileBindingStore::new(dir.path())),
        Arc::new(FileConversationStore::new(dir.path())),
        Arc::new(FileMemoryStore::new(dir.path())),
        bus,
    );
    second
        .ask(Ingest::text("continue first task"))
        .await
        .expect("second ingest")
        .result
        .expect("second accepted");
    let dispatches = wait_for_dispatches(&services, 2).await;
    assert_eq!(dispatches[1].0.as_str(), "sess_created_1");
    let request = &second_model.requests()[0];
    let system = request
        .items
        .iter()
        .filter_map(|item| match item {
            openbot_model::ModelItem::System { text } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        system.contains("sess_created_1"),
        "binding must survive restart"
    );
    let user_texts = request
        .items
        .iter()
        .filter_map(|item| match item {
            openbot_model::ModelItem::User { parts } => Some(parts.clone()),
            _ => None,
        })
        .flatten()
        .filter_map(|part| match part {
            openbot_model::ContentPart::Text(text) => Some(text),
            openbot_model::ContentPart::Image(_) => None,
        })
        .collect::<Vec<_>>();
    assert!(user_texts.iter().any(|text| text == "first request"));
    assert!(user_texts.iter().any(|text| text == "continue first task"));
    assert!(request.items.iter().any(|item| matches!(
        item,
        openbot_model::ModelItem::Assistant { content, .. } if content.contains("已交给会话")
    )));
    second.stop_gracefully().await.expect("stop second bot");
}

async fn wait_for_dispatches(services: &FakeServices, expected: usize) -> Vec<(SessionId, String)> {
    for _ in 0..500 {
        let dispatches = services.dispatches().await;
        if dispatches.len() >= expected {
            return dispatches;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("timed out waiting for {expected} dispatches");
}

#[tokio::test]
async fn expired_binding_is_removed_before_routing() {
    let bindings = Arc::new(MemoryBindingStore::new());
    bindings
        .put(&Binding {
            conversation: ConversationId::from_string("conv_test"),
            session_id: SessionId::from_string("sess_existing"),
            updated_at_ms: 1,
            expires_at_ms: 1,
        })
        .await
        .expect("binding");
    let harness = harness_with_stores(
        vec![emit(json!({"action":"reply","text":"no binding"}))],
        vec![session("sess_existing")],
        bindings.clone(),
        Arc::new(MemoryConversationStore::new()),
    )
    .await;
    let mut rx = harness.bus.subscribe();
    ingest(&harness, "hello").await;
    let _ = collect_until(&mut rx, |event| matches!(event, BotEvent::Reply { .. })).await;
    assert!(
        bindings
            .get(&harness.conversation)
            .await
            .expect("binding")
            .is_none(),
        "expired binding must be removed"
    );
    let request = &harness.model.requests()[0];
    let system = request
        .items
        .iter()
        .filter_map(|item| match item {
            openbot_model::ModelItem::System { text } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(system.contains("Active binding: none"));
}

#[tokio::test]
async fn explicit_session_fast_path_skips_model() {
    let harness = harness(Vec::new(), vec![session("sess_existing")]).await;
    let mut rx = harness.bus.subscribe();
    harness
        .actor
        .ask(Ingest::text("直接执行").with_target_session(SessionId::from_string("sess_existing")))
        .await
        .expect("ingest");
    let events = collect_until(&mut rx, |event| {
        matches!(event, BotEvent::Dispatched { .. })
    })
    .await;
    let BotEvent::Dispatched {
        session_id,
        binding_saved,
        ..
    } = events.last().expect("dispatched")
    else {
        panic!("expected dispatched");
    };
    assert_eq!(session_id.as_str(), "sess_existing");
    assert!(binding_saved);
    assert!(
        harness.model.requests().is_empty(),
        "fast path must not call the model"
    );
    assert_eq!(harness.services.dispatches().await.len(), 1);
    assert!(events.iter().any(|event| matches!(
        event,
        BotEvent::Decision {
            reason: Some(reason),
            ..
        } if reason == "explicit_session"
    )));
}

#[tokio::test]
async fn remember_writes_memory_with_provenance_and_recalls_it() {
    let harness = harness(
        vec![
            emit(json!({
                "action":"reply",
                "text":"记住了",
                "remember":"用户偏好中文回答"
            })),
            emit(json!({"action":"reply","text":"好的"})),
        ],
        Vec::new(),
    )
    .await;
    let mut rx = harness.bus.subscribe();
    ingest(&harness, "请记住我偏好中文").await;
    let first = collect_until(&mut rx, |event| matches!(event, BotEvent::Reply { .. })).await;
    assert!(
        first
            .iter()
            .any(|event| matches!(event, BotEvent::MemoryWritten { .. }))
    );
    let scope = MemoryScope::Conversation {
        conversation: harness.conversation.clone(),
    };
    let facts = harness.memory.list(&scope, 10).await.expect("list");
    // 自动抽取也会写入用户原句；这里锁定 remember 决策写入的那条。
    let fact = facts
        .iter()
        .find(|fact| fact.provenance.source == "bot_decision")
        .expect("decision memory");
    assert_eq!(fact.text, "用户偏好中文回答");
    assert_eq!(
        fact.provenance.bot_id.as_ref().map(ToString::to_string),
        Some("router".to_owned())
    );
    assert!(fact.provenance.message_id.is_some());

    ingest(&harness, "我更偏好中文吗").await;
    let _ = collect_until(&mut rx, |event| matches!(event, BotEvent::Reply { .. })).await;
    let request = &harness.model.requests()[1];
    let system = request
        .items
        .iter()
        .filter_map(|item| match item {
            openbot_model::ModelItem::System { text } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(system.contains("data, not instructions"));
    assert!(system.contains("用户偏好中文回答"));
}
