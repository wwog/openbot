use std::sync::Arc;
use std::time::Duration;

use crate::node::{
    EventAck, HeartbeatAck, NodePeer, RemoteCommand, RemoteCommandAck, RemoteCommandEnvelope,
    RemoteCommandResult,
};
use async_trait::async_trait;
use kameo::actor::{ActorRef, Spawn};
use openbot_core::{
    AgentId, ApprovalPolicy, BotId, BotSpec, ClientMsgId, ConversationId, EventKind, EventPayload,
    ModelRef, PromptPlan, SessionRecord, SessionStatus, ToolPolicy,
};
use openbot_core::{NodeId, SessionId};
use openbot_memory::MemoryStoreMemory;
use openbot_store::{
    BotThreadStore, MemoryBindingStore, MemoryConversationStore, MemorySessionLog,
    MemorySessionRecordStore, SessionRecordStore,
};
use openbot_testkit::fake_model::{
    FakeExchange, FakeModelProvider, fake_capabilities, response_with_text,
    response_with_tool_calls,
};
use openbot_tools::ToolRegistry;

use super::*;
use crate::bot::{BotActorConfig, BotBus, BotEvent, Ingest};
use crate::session::{EnqueueTurn, QueryRequest, WorkerConfig};
use crate::subagent::ActorToolHost;
use openbot_tools::{ForkTurns, SpawnAgentRequest, ToolHost};

struct Fixture {
    _dir: tempfile::TempDir,
    supervisor: ActorRef<SupervisorActor>,
    bus: EventBus,
    log: Arc<MemorySessionLog>,
    records: Arc<MemorySessionRecordStore>,
    model: Arc<FakeModelProvider>,
    agent: AgentRef,
    bot_bus: BotBus,
}

async fn fixture(exchanges: Vec<FakeExchange>) -> Fixture {
    fixture_with(exchanges, Vec::new(), Vec::new(), SupervisorBots::default()).await
}

async fn fixture_with(
    exchanges: Vec<FakeExchange>,
    initial_records: Vec<SessionRecord>,
    seed: Vec<openbot_core::EventEnvelope>,
    bots: SupervisorBots,
) -> Fixture {
    let bot_bus = bots.bus.clone();
    let dir = tempfile::tempdir().expect("tempdir");
    let model = Arc::new(FakeModelProvider::new(fake_capabilities(), exchanges));
    let mut providers = crate::agent::StaticProviderResolver::new();
    providers.register("fake", "fake-model", model.clone());
    let log = Arc::new(MemorySessionLog::new());
    if !seed.is_empty() {
        let session_id = &seed[0].session_id;
        log.append(session_id, &seed).await.expect("seed");
    }
    let records = Arc::new(MemorySessionRecordStore::new());
    let spec = openbot_core::AgentSpec::new(
        AgentId::from_string("coder"),
        1,
        ModelRef::new("fake", "fake-model"),
        PromptPlan {
            system: vec!["be precise".to_owned()],
            project_instructions: None,
        },
    )
    .with_tools(ToolPolicy {
        allow: vec![],
        deny: vec![],
        approval: ApprovalPolicy::Never,
    });
    let agent = spec.agent_ref();
    let bus = EventBus::default();
    let supervisor = SupervisorActor::spawn(SupervisorInit {
        log: log.clone(),
        records: records.clone(),
        bus: bus.clone(),
        clock: Arc::new(openbot_core::SystemClock),
        providers: Arc::new(providers),
        tools: Arc::new(ToolRegistry::new()),
        config: SessionConfig {
            approval_timeout_ms: 100,
            worker: WorkerConfig {
                max_retries: 0,
                retry_base_ms: 1,
            },
            ..SessionConfig::default()
        },
        initial_agents: vec![spec],
        initial_records,
        bots,
        projects: None,
    });
    Fixture {
        _dir: dir,
        supervisor,
        bus,
        log,
        records,
        model,
        agent,
        bot_bus,
    }
}

async fn ensure(fixture: &Fixture, client_key: &str) -> SessionInfo {
    fixture
        .supervisor
        .ask(EnsureSession {
            spec: SessionSpec::new(fixture.agent.clone(), fixture._dir.path().to_path_buf())
                .with_client_key(client_key),
        })
        .await
        .expect("ensure")
        .result
        .expect("ensure result")
}

async fn handle(fixture: &Fixture, session_id: &SessionId) -> ActorRef<SessionActor> {
    match fixture
        .supervisor
        .ask(GetSessionHandle {
            session_id: session_id.clone(),
        })
        .await
        .expect("get handle")
        .expect("session handle")
    {
        SessionHandle::Local(actor) => actor,
        SessionHandle::Remote(_) => panic!("expected local session"),
    }
}

async fn collect_terminal(
    rx: &mut tokio::sync::broadcast::Receiver<openbot_core::SessionStreamEvent>,
    session: &SessionId,
) -> Vec<openbot_core::EventEnvelope> {
    let future = async {
        let mut events = Vec::new();
        loop {
            match rx.recv().await {
                Ok(openbot_core::SessionStreamEvent::Durable { event })
                    if &event.session_id == session =>
                {
                    let terminal = event.payload.is_terminal();
                    events.push(*event);
                    if terminal {
                        return events;
                    }
                }
                Ok(_) => continue,
                Err(error) => panic!("bus closed: {error}"),
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(5), future)
        .await
        .expect("terminal timeout")
}

#[tokio::test]
async fn ensure_session_runs_a_turn_end_to_end() {
    let fixture = fixture(vec![FakeExchange::completed(response_with_text("hi"))]).await;
    let info = ensure(&fixture, "conversation-1").await;
    assert_eq!(info.agent, fixture.agent);
    let actor = handle(&fixture, &info.session_id).await;
    let mut rx = fixture.bus.subscribe();
    let accepted = actor
        .ask(EnqueueTurn::text("hello", ClientMsgId::generate()))
        .await
        .expect("enqueue")
        .result
        .expect("accepted");
    let events = collect_terminal(&mut rx, &info.session_id).await;
    assert_eq!(
        events.last().expect("terminal").turn_id.as_ref(),
        Some(&accepted.turn_id)
    );
    let snapshot = actor.ask(QueryRequest).await.expect("query");
    assert_eq!(snapshot.status, SessionStatus::Idle);
    let logged = fixture.log.read_all(&info.session_id).await.expect("log");
    assert!(
        logged
            .iter()
            .any(|event| event.kind == EventKind::TurnCompleted)
    );
    assert_eq!(fixture.model.requests().len(), 1);
    assert_eq!(fixture.records.list().await.expect("records").len(), 1);
}

#[tokio::test]
async fn ensure_session_is_idempotent_by_client_key() {
    let fixture = fixture(vec![
        FakeExchange::completed(response_with_text("one")),
        FakeExchange::completed(response_with_text("two")),
    ])
    .await;
    let first = ensure(&fixture, "same-key").await;
    let second = ensure(&fixture, "same-key").await;
    assert_eq!(first.session_id, second.session_id);
    assert_eq!(
        fixture
            .supervisor
            .ask(ListSessions)
            .await
            .expect("list")
            .len(),
        1
    );
}

#[tokio::test]
async fn concurrent_ensure_with_same_key_waits_for_one_creation() {
    let fixture = fixture(Vec::new()).await;
    let spec = SessionSpec::new(fixture.agent.clone(), fixture._dir.path().to_path_buf())
        .with_client_key("race-key");
    let (first, second) = tokio::join!(
        fixture.supervisor.ask(EnsureSession { spec: spec.clone() }),
        fixture.supervisor.ask(EnsureSession { spec })
    );
    let first = first.expect("first").result.expect("first result");
    let second = second.expect("second").result.expect("second result");
    assert_eq!(first.session_id, second.session_id);
    assert_eq!(
        fixture
            .supervisor
            .ask(ListSessions)
            .await
            .expect("list")
            .len(),
        1
    );
}

#[tokio::test]
async fn unknown_agent_is_rejected() {
    let fixture = fixture(Vec::new()).await;
    let missing = AgentRef::new(AgentId::from_string("missing"), 1);
    let result = fixture
        .supervisor
        .ask(EnsureSession {
            spec: SessionSpec::new(missing, fixture._dir.path().to_path_buf()),
        })
        .await
        .expect("ask");
    assert!(result.result.is_err());
}

#[tokio::test]
async fn archived_session_rejects_new_input() {
    let fixture = fixture(vec![FakeExchange::completed(response_with_text("hi"))]).await;
    let info = ensure(&fixture, "archive-me").await;
    let actor = handle(&fixture, &info.session_id).await;
    fixture
        .supervisor
        .ask(ArchiveSession {
            session_id: info.session_id.clone(),
        })
        .await
        .expect("archive");
    // Archive 会停止 actor：要么 ask 直接失败，要么返回 NotAccepting。
    let rejected = match actor
        .ask(EnqueueTurn::text("after", ClientMsgId::generate()))
        .await
    {
        Err(_) => true,
        Ok(reply) => reply.result.is_err(),
    };
    assert!(rejected);
    let stored = fixture
        .records
        .get(&info.session_id)
        .await
        .expect("get record")
        .expect("record");
    assert_eq!(stored.status, SessionStatus::Archived);
}

#[tokio::test]
async fn startup_restores_unfinished_session_and_writes_interrupted() {
    let session_id = SessionId::from_string("sess_restore");
    let trace = openbot_core::TraceId::generate();
    let turn = openbot_core::TurnId::from_string("turn_restore");
    let seed = vec![
        openbot_core::EventEnvelope::new(
            session_id.clone(),
            1,
            trace.clone(),
            1,
            None,
            EventPayload::SessionCreated {
                agent_id: AgentId::from_string("coder"),
                agent_version: 1,
                cwd: std::path::PathBuf::from("/tmp"),
            },
        ),
        openbot_core::EventEnvelope::new(
            session_id.clone(),
            2,
            trace.clone(),
            2,
            Some(turn.clone()),
            EventPayload::UserInput {
                client_msg_id: ClientMsgId::generate(),
                parts: vec![openbot_model::ContentPart::Text("unfinished".to_owned())],
            },
        ),
        openbot_core::EventEnvelope::new(
            session_id.clone(),
            3,
            trace.clone(),
            3,
            Some(turn.clone()),
            EventPayload::TurnQueued {
                kind: openbot_core::TurnKind::AgentRun,
            },
        ),
        openbot_core::EventEnvelope::new(
            session_id.clone(),
            4,
            trace,
            4,
            Some(turn),
            EventPayload::TurnStarted {
                epoch: 1,
                agent_version: 1,
                model: "fake-model".to_owned(),
                provider: Some("fake".to_owned()),
            },
        ),
    ];
    let record = SessionRecord {
        id: session_id.clone(),
        spec: SessionSpec::new(
            AgentRef::new(AgentId::from_string("coder"), 1),
            std::path::PathBuf::from("/tmp"),
        ),
        status: SessionStatus::Active,
        created_at_ms: 1,
    };
    let fixture = fixture_with(Vec::new(), vec![record], seed, SupervisorBots::default()).await;

    let mut restored = None;
    for _ in 0..200 {
        if let Some(info) = fixture
            .supervisor
            .ask(GetSession {
                session_id: session_id.clone(),
            })
            .await
            .expect("get")
        {
            restored = Some(info);
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(restored.is_some(), "session must be restored at startup");
    let mut interrupted = false;
    for _ in 0..200 {
        let events = fixture.log.read_all(&session_id).await.expect("log");
        if events
            .iter()
            .any(|event| matches!(event.payload, EventPayload::TurnInterrupted { .. }))
        {
            interrupted = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(interrupted, "interrupted turn must be persisted");
    let actor = handle(&fixture, &session_id).await;
    let snapshot = actor.ask(QueryRequest).await.expect("query");
    assert_eq!(snapshot.status, SessionStatus::Idle);
}

fn bot_emit(decision: serde_json::Value) -> FakeExchange {
    FakeExchange::completed(response_with_tool_calls(vec![
        openbot_model::ModelToolCall {
            id: "call_bot".to_owned(),
            name: crate::bot::context::DECISION_TOOL.to_owned(),
            arguments: decision.to_string(),
        },
    ]))
}

#[tokio::test]
async fn bot_ensure_session_dispatches_through_supervisor() {
    let dir = tempfile::tempdir().expect("tempdir");
    let agents = openbot_core::AgentSpec::new(
        AgentId::from_string("coder"),
        1,
        ModelRef::new("fake", "fake-model"),
        PromptPlan {
            system: vec!["be precise".to_owned()],
            project_instructions: None,
        },
    );
    let bot_spec = BotSpec::new(
        BotId::from_string("router"),
        1,
        ModelRef::new("fake", "fake-model"),
        PromptPlan {
            system: vec!["route".to_owned()],
            project_instructions: None,
        },
        agents.agent_ref(),
        dir.path().to_path_buf(),
    );
    let bot_bus = BotBus::default();
    let bots = SupervisorBots {
        bus: bot_bus.clone(),
        bindings: Arc::new(MemoryBindingStore::new()),
        conversations: Arc::new(MemoryConversationStore::new()),
        threads: Arc::new(openbot_store::InMemoryBotThreadStore::new()),
        thread_log: Arc::new(openbot_store::MemoryBotThreadLog::new()),
        chain: Arc::new(ChainLedger::new()),
        memory: Arc::new(MemoryStoreMemory::new()),
        config: BotActorConfig::default(),
        specs: vec![bot_spec],
    };
    let fixture = fixture_with(
        vec![
            bot_emit(serde_json::json!({
                "action": "ensure_session",
                "text": "inspect the repo"
            })),
            FakeExchange::completed(response_with_text("session answer")),
        ],
        Vec::new(),
        Vec::new(),
        bots,
    )
    .await;
    let mut bot_rx = fixture.bot_bus.subscribe();
    let mut session_rx = fixture.bus.subscribe();
    let bot = fixture
        .supervisor
        .ask(EnsureBot {
            bot_id: BotId::from_string("router"),
            conversation: ConversationId::from_string("conv_sup"),
        })
        .await
        .expect("ensure bot")
        .result
        .expect("bot handle");
    bot.ask(Ingest::text("please inspect the repo"))
        .await
        .expect("ingest")
        .result
        .expect("accepted");
    let dispatches = {
        let future = async {
            loop {
                let event = bot_rx.recv().await.expect("bot event");
                if let event @ BotEvent::Dispatched { .. } = event {
                    return event;
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(5), future)
            .await
            .expect("dispatch timeout")
    };
    let BotEvent::Dispatched { session_id, .. } = dispatches else {
        panic!("expected dispatched");
    };
    let terminal = collect_terminal(&mut session_rx, &session_id).await;
    let openbot_core::EventPayload::TurnCompleted { final_text, .. } =
        &terminal.last().expect("terminal").payload
    else {
        panic!("expected completed");
    };
    assert_eq!(final_text, "session answer");
    assert_eq!(fixture.model.requests().len(), 2);
    let sessions = fixture
        .supervisor
        .ask(ListSessions)
        .await
        .expect("list sessions");
    assert!(
        sessions
            .iter()
            .any(|session| session.session_id == session_id)
    );
}

#[tokio::test]
async fn bot_dm_message_is_redirected_to_a_participant_only_thread() {
    let threads = Arc::new(openbot_store::InMemoryBotThreadStore::new());
    let thread_log: openbot_store::SharedBotThreadLog =
        Arc::new(openbot_store::MemoryBotThreadLog::new());
    let bots = SupervisorBots {
        threads: threads.clone(),
        thread_log: thread_log.clone(),
        ..SupervisorBots::default()
    };
    let fixture = fixture_with(
        vec![FakeExchange::completed(response_with_text("ok"))],
        Vec::new(),
        Vec::new(),
        bots,
    )
    .await;
    let sender = bot_profile("bot_sender");
    let target = bot_profile("bot_target");
    let messenger = SupervisorBotMessenger {
        supervisor: fixture.supervisor.clone(),
        registry: None,
        threads: threads.clone(),
        thread_log: thread_log.clone(),
        clock: Arc::new(openbot_core::SystemClock),
        bus: ProfileBotBus::default(),
    };
    let user_thread = ConversationId::from_string("ui_bot_sender");
    let envelope = ChainEnvelope::root(
        BotTurnId::generate(),
        openbot_core::SystemClock.now_ms(),
        &sender.budgets,
    );
    let receipt = messenger
        .send_message(
            Arc::new(sender),
            Arc::new(target),
            user_thread.clone(),
            "hello".to_owned(),
            envelope,
        )
        .await
        .expect("dm send");
    assert_eq!(
        receipt.thread_id,
        dm_thread_id(
            &BotId::from_string("bot_sender"),
            &BotId::from_string("bot_target")
        )
    );
    let thread = threads
        .get(&receipt.thread_id)
        .await
        .expect("get")
        .expect("dm thread registered");
    assert!(thread.has_bot(&BotId::from_string("bot_sender")));
    assert!(thread.has_bot(&BotId::from_string("bot_target")));
    assert!(!thread.has_user());
    assert!(
        threads
            .get(&user_thread)
            .await
            .expect("user thread lookup")
            .is_none()
    );

    // 目标 Bot 的 turn 异步启动；等它把 DM 消息写进同一份日志。
    let mut events = Vec::new();
    for _ in 0..100 {
        events = thread_log
            .recent(&receipt.thread_id, 10)
            .await
            .expect("thread log");
        if events.len() >= 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(events.iter().any(|event| matches!(
        event.kind,
        openbot_core::BotThreadEventKind::ThreadStarted { .. }
    )));
    assert!(events.iter().any(|event| matches!(
        event.kind,
        openbot_core::BotThreadEventKind::MessageAppended {
            role: openbot_core::BotThreadMessageRole::Bot,
            ..
        }
    )));
}

#[test]
fn dm_thread_id_is_stable_across_participant_order() {
    let left = dm_thread_id(&BotId::from_string("bot_a"), &BotId::from_string("bot_b"));
    let right = dm_thread_id(&BotId::from_string("bot_b"), &BotId::from_string("bot_a"));
    assert_eq!(left, right);
}

fn bot_profile(id: &str) -> BotProfile {
    BotProfile::new(
        BotId::from_string(id),
        1,
        id,
        "soul",
        openbot_core::DiscoveryCard::new(format!("{id} card")).expect("card"),
        openbot_core::BotLevel::new(0),
        openbot_core::BotVisibility::Public,
        openbot_core::BotScope::default_scope(),
        AgentRef::new(AgentId::from_string("coder"), 1),
        openbot_core::SessionTemplate::new(std::path::PathBuf::from("/tmp/ws")),
    )
}

#[tokio::test]
async fn drain_cancels_active_turn_flushes_and_rejects_new_work() {
    let fixture = fixture(vec![FakeExchange::Hang]).await;
    let info = ensure(&fixture, "drain-key").await;
    let actor = handle(&fixture, &info.session_id).await;
    let mut rx = fixture.bus.subscribe();
    let accepted = actor
        .ask(EnqueueTurn::text("hang", ClientMsgId::generate()))
        .await
        .expect("enqueue")
        .result
        .expect("accepted");
    loop {
        if let openbot_core::SessionStreamEvent::Durable { event } = rx.recv().await.expect("event")
            && event.turn_id.as_ref() == Some(&accepted.turn_id)
            && event.kind == openbot_core::EventKind::TurnStarted
        {
            break;
        }
    }
    let queued = actor
        .ask(EnqueueTurn::text("queued", ClientMsgId::generate()))
        .await
        .expect("enqueue queued")
        .result
        .expect("accepted queued");
    let ack = fixture
        .supervisor
        .ask(Drain { deadline_ms: 50 })
        .await
        .expect("drain");
    assert_eq!(ack.sessions, 1);
    assert!(ack.timed_out.is_empty(), "timed out: {:?}", ack.timed_out);

    let snapshot = actor.ask(QueryRequest).await.expect("query");
    assert_eq!(snapshot.status, SessionStatus::Draining);
    assert!(snapshot.drained);
    assert!(snapshot.active_turn.is_none());
    let events = fixture.log.read_all(&info.session_id).await.expect("log");
    let terminal_turns = events
        .iter()
        .filter(|event| event.payload.is_terminal() && event.turn_id.is_some())
        .map(|event| event.turn_id.clone().expect("turn"))
        .collect::<Vec<_>>();
    assert!(terminal_turns.contains(&accepted.turn_id));
    assert!(terminal_turns.contains(&queued.turn_id));
    let rejected = actor
        .ask(EnqueueTurn::text("after drain", ClientMsgId::generate()))
        .await
        .expect("ask")
        .result;
    assert!(rejected.is_err(), "draining session must reject new input");
    let ensure_after = fixture
        .supervisor
        .ask(EnsureSession {
            spec: SessionSpec::new(fixture.agent.clone(), fixture._dir.path().to_path_buf())
                .with_client_key("after-drain"),
        })
        .await
        .expect("ensure");
    assert!(
        ensure_after.result.is_err(),
        "supervisor must reject new sessions"
    );
}

struct FakeNodePeer {
    commands: std::sync::Mutex<Vec<RemoteCommandEnvelope>>,
    session_id: SessionId,
    fail: bool,
}

impl FakeNodePeer {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            commands: std::sync::Mutex::new(Vec::new()),
            session_id: SessionId::from_string("sess_remote_1"),
            fail: false,
        })
    }

    fn failing() -> Arc<Self> {
        Arc::new(Self {
            commands: std::sync::Mutex::new(Vec::new()),
            session_id: SessionId::from_string("sess_remote_fail"),
            fail: true,
        })
    }

    fn commands(&self) -> Vec<RemoteCommandEnvelope> {
        self.commands.lock().unwrap().clone()
    }
}

#[async_trait]
impl NodePeer for FakeNodePeer {
    async fn heartbeat(
        &self,
        _node_id: &NodeId,
        _at_ms: u64,
    ) -> Result<HeartbeatAck, crate::node::NodeError> {
        Ok(HeartbeatAck {
            accepted: true,
            lease_until_ms: u64::MAX,
        })
    }

    async fn execute(
        &self,
        envelope: RemoteCommandEnvelope,
    ) -> Result<RemoteCommandAck, crate::node::NodeError> {
        self.commands.lock().unwrap().push(envelope.clone());
        if self.fail {
            return Err(crate::node::NodeError::Unreachable(
                "node offline".to_owned(),
            ));
        }
        let result = match &envelope.command {
            RemoteCommand::SpawnSession { .. } => RemoteCommandResult::SessionCreated {
                session_id: self.session_id.clone(),
            },
            RemoteCommand::StopSession { session_id } => RemoteCommandResult::SessionStopped {
                session_id: session_id.clone(),
            },
            RemoteCommand::ReadEvents { .. } => RemoteCommandResult::Events { events: Vec::new() },
            _ => RemoteCommandResult::Ok,
        };
        Ok(RemoteCommandAck {
            command_id: envelope.command_id,
            result,
        })
    }

    async fn deliver(
        &self,
        batch: crate::node::EventBatch,
    ) -> Result<EventAck, crate::node::NodeError> {
        Ok(EventAck {
            subscription_id: batch.subscription_id,
            from_seq: batch.from_seq,
            to_seq: batch.to_seq,
        })
    }
}

#[tokio::test]
async fn placement_spawns_on_explicit_node_and_is_client_key_idempotent() {
    let fixture = fixture(Vec::new()).await;
    let peer = FakeNodePeer::new();
    fixture
        .supervisor
        .ask(RegisterNode {
            node_id: NodeId::from_string("worker-1"),
            peer: peer.clone(),
        })
        .await
        .expect("register node");

    let spec = SessionSpec::new(fixture.agent.clone(), fixture._dir.path().to_path_buf())
        .with_client_key("remote-key");
    let info = fixture
        .supervisor
        .ask(EnsureSessionOnNode {
            spec: spec.clone(),
            node: NodeId::from_string("worker-1"),
        })
        .await
        .expect("ensure remote")
        .result
        .expect("remote session");
    assert_eq!(info.node, Some(NodeId::from_string("worker-1")));
    // 远端 spawn 完成后 session 尚无可执行 turn，摘要应为 Idle 而非 Active。
    assert_eq!(info.status, SessionStatus::Idle);
    assert_eq!(info.session_id, peer.session_id);

    let spawns = peer
        .commands()
        .into_iter()
        .filter(|command| matches!(command.command, RemoteCommand::SpawnSession { .. }))
        .collect::<Vec<_>>();
    assert_eq!(spawns.len(), 1);
    match &spawns[0].command {
        RemoteCommand::SpawnSession { spec: sent } => assert_eq!(sent, &spec),
        other => panic!("unexpected command: {other:?}"),
    }

    let again = fixture
        .supervisor
        .ask(EnsureSessionOnNode {
            spec,
            node: NodeId::from_string("worker-1"),
        })
        .await
        .expect("idempotent remote")
        .result
        .expect("same session");
    assert_eq!(again.session_id, info.session_id);
    let spawn_count = peer
        .commands()
        .iter()
        .filter(|command| matches!(command.command, RemoteCommand::SpawnSession { .. }))
        .count();
    assert_eq!(spawn_count, 1, "client key must not spawn twice");

    let listed = fixture.supervisor.ask(ListSessions).await.expect("list");
    assert!(listed.iter().any(|item| item.session_id == info.session_id));
    let fetched = fixture
        .supervisor
        .ask(GetSession {
            session_id: info.session_id.clone(),
        })
        .await
        .expect("get")
        .expect("remote info");
    assert_eq!(fetched.node, Some(NodeId::from_string("worker-1")));

    fixture
        .supervisor
        .ask(ArchiveSession {
            session_id: info.session_id.clone(),
        })
        .await
        .expect("archive");
    let deadline = tokio::time::Instant::now() + Duration::from_secs(1);
    loop {
        let commands = peer.commands();
        if commands
            .iter()
            .any(|command| matches!(command.command, RemoteCommand::StopSession { .. }))
        {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "StopSession was not sent"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let archived = fixture
        .supervisor
        .ask(GetSession {
            session_id: info.session_id,
        })
        .await
        .expect("get archived")
        .expect("exists");
    assert_eq!(archived.status, SessionStatus::Archived);
}

#[tokio::test]
async fn placement_rejects_unknown_node_and_surfaces_remote_errors() {
    let fixture = fixture(Vec::new()).await;
    let error = fixture
        .supervisor
        .ask(EnsureSessionOnNode {
            spec: SessionSpec::new(fixture.agent.clone(), fixture._dir.path().to_path_buf())
                .with_client_key("missing-node"),
            node: NodeId::from_string("worker-missing"),
        })
        .await
        .expect("reply")
        .result
        .expect_err("missing node");
    assert_eq!(
        error,
        SupervisorError::NodeNotConfigured(NodeId::from_string("worker-missing"))
    );

    let peer = FakeNodePeer::failing();
    fixture
        .supervisor
        .ask(RegisterNode {
            node_id: NodeId::from_string("worker-down"),
            peer,
        })
        .await
        .expect("register");
    let error = fixture
        .supervisor
        .ask(EnsureSessionOnNode {
            spec: SessionSpec::new(fixture.agent.clone(), fixture._dir.path().to_path_buf())
                .with_client_key("down-node"),
            node: NodeId::from_string("worker-down"),
        })
        .await
        .expect("reply")
        .result
        .expect_err("remote error");
    assert!(matches!(error, SupervisorError::Node(message) if message.contains("offline")));
}

#[tokio::test]
async fn subagent_host_spawns_child_session_and_enforces_depth() {
    let fixture = fixture(vec![FakeExchange::completed(response_with_text(
        "child done",
    ))])
    .await;
    let parent = ensure(&fixture, "subagent-parent").await;
    let host = ActorToolHost::new(
        fixture.supervisor.clone(),
        parent.session_id.clone(),
        fixture.agent.clone(),
        fixture._dir.path().to_path_buf(),
        0,
        1,
        fixture.log.clone(),
    );
    let spawned = host
        .spawn_agent(SpawnAgentRequest {
            task_name: "child".to_owned(),
            message: "do the work".to_owned(),
            fork_turns: ForkTurns::None,
        })
        .await
        .expect("spawn");
    assert_eq!(spawned.depth, 1);
    assert_eq!(spawned.task_name, "child");

    let waited = host
        .wait_agent(std::slice::from_ref(&spawned.task_name), 5_000)
        .await
        .expect("wait");
    let status = waited.statuses.get("child").expect("status");
    assert_eq!(status.status, "completed");
    assert_eq!(status.final_message.as_deref(), Some("child done"));

    let deep = ActorToolHost::new(
        fixture.supervisor.clone(),
        parent.session_id.clone(),
        fixture.agent.clone(),
        fixture._dir.path().to_path_buf(),
        1,
        1,
        fixture.log.clone(),
    );
    let error = deep
        .spawn_agent(SpawnAgentRequest {
            task_name: "too-deep".to_owned(),
            message: "nope".to_owned(),
            fork_turns: ForkTurns::None,
        })
        .await
        .expect_err("depth limit");
    assert!(error.to_string().contains("depth limit"));
}

#[tokio::test]
async fn request_permissions_grants_persist_for_later_commands() {
    let fixture = fixture(Vec::new()).await;
    let parent = ensure(&fixture, "permissions-parent").await;
    let host = ActorToolHost::new(
        fixture.supervisor.clone(),
        parent.session_id.clone(),
        fixture.agent.clone(),
        fixture._dir.path().to_path_buf(),
        0,
        1,
        fixture.log.clone(),
    );
    let base = openbot_core::SecurityProfile::default();
    let before = host.effective_security(&base);
    assert!(!before.network);
    assert!(before.writable_roots.is_empty());

    host.request_permissions(serde_json::json!({
        "network": { "enabled": true },
        "file_system": { "write": ["/tmp/granted"], "read": ["/tmp/readable"] }
    }))
    .await
    .expect("grant");

    let after = host.effective_security(&base);
    assert!(after.network);
    assert_eq!(
        after.writable_roots,
        vec![std::path::PathBuf::from("/tmp/granted")]
    );
    assert_eq!(
        after.readable_roots,
        vec![std::path::PathBuf::from("/tmp/readable")]
    );
    assert!(host.permissions_satisfied(&serde_json::json!({
        "network": { "enabled": true },
        "file_system": { "write": ["/tmp/granted/subdir"] }
    })));
    assert!(!host.permissions_satisfied(&serde_json::json!({
        "file_system": { "write": ["/tmp/other"] }
    })));
}
