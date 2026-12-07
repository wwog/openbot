use std::sync::Arc;
use std::time::Duration;

use kameo::actor::{ActorRef, Spawn};
use openbot_core::{
    AgentId, ApprovalPolicy, ClientMsgId, EventKind, EventPayload, ModelRef, PromptPlan,
    SessionRecord, SessionStatus, ToolPolicy,
};
use openbot_store::{MemorySessionLog, MemorySessionRecordStore, SessionRecordStore};
use openbot_testkit::fake_model::{
    FakeExchange, FakeModelProvider, fake_capabilities, response_with_text,
};
use openbot_tools::ToolRegistry;

use super::*;
use crate::session::{EnqueueTurn, QueryRequest, WorkerConfig};

struct Fixture {
    _dir: tempfile::TempDir,
    supervisor: ActorRef<SupervisorActor>,
    bus: EventBus,
    log: Arc<MemorySessionLog>,
    records: Arc<MemorySessionRecordStore>,
    model: Arc<FakeModelProvider>,
    agent: AgentRef,
}

async fn fixture(exchanges: Vec<FakeExchange>) -> Fixture {
    fixture_with(exchanges, Vec::new(), Vec::new()).await
}

async fn fixture_with(
    exchanges: Vec<FakeExchange>,
    initial_records: Vec<SessionRecord>,
    seed: Vec<openbot_core::EventEnvelope>,
) -> Fixture {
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
    });
    Fixture {
        _dir: dir,
        supervisor,
        bus,
        log,
        records,
        model,
        agent,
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
    fixture
        .supervisor
        .ask(GetSessionHandle {
            session_id: session_id.clone(),
        })
        .await
        .expect("get handle")
        .expect("session handle")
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
    let fixture = fixture_with(Vec::new(), vec![record], seed).await;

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
