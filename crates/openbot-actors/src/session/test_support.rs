//! 测试装配：FakeModel + SessionActor + EventBus + 临时工作区。
//! 只编译进 test；生产代码不依赖这里的任何类型。

use std::sync::Arc;
use std::time::Duration;

use kameo::actor::{ActorRef, Spawn};
use openbot_core::{
    AgentId, ApprovalPolicy, ClientMsgId, ModelRef, PromptPlan, SessionStatus, ToolPolicy,
};
use openbot_store::MemorySessionLog;
use openbot_testkit::fake_model::{FakeExchange, FakeModelProvider, fake_capabilities};
use openbot_tools::{ApplyPatchTool, ShellTool, ToolRegistry};
use tokio::sync::broadcast::Receiver;

use crate::agent::{AgentCatalog, StaticProviderResolver};
use crate::bus::EventBus;
use crate::session::{
    Accepted, EnqueueTurn, QueryRequest, RecoveredSession, SessionActor, SessionConfig,
    SessionInit, SessionSnapshot, SessionState, WorkerConfig,
};

pub(crate) struct Harness {
    pub(crate) _dir: tempfile::TempDir,
    pub(crate) actor: ActorRef<SessionActor>,
    pub(crate) bus: EventBus,
    pub(crate) log: Arc<MemorySessionLog>,
    pub(crate) session_id: openbot_core::SessionId,
    pub(crate) model: Arc<FakeModelProvider>,
}

pub(crate) async fn harness(
    exchanges: Vec<FakeExchange>,
    approval: ApprovalPolicy,
    config: SessionConfig,
) -> Harness {
    let log = Arc::new(MemorySessionLog::new());
    harness_with(
        openbot_core::SessionId::generate(),
        log,
        exchanges,
        approval,
        config,
        None,
    )
    .await
}

pub(crate) async fn harness_with(
    session_id: openbot_core::SessionId,
    log: Arc<MemorySessionLog>,
    exchanges: Vec<FakeExchange>,
    approval: ApprovalPolicy,
    config: SessionConfig,
    recovery: Option<RecoveredSession>,
) -> Harness {
    let dir = tempfile::tempdir().expect("tempdir");
    let model = Arc::new(FakeModelProvider::new(fake_capabilities(), exchanges));
    let mut providers = StaticProviderResolver::new();
    providers.register("fake", "fake-model", model.clone());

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
        allow: vec!["shell".to_owned(), "apply_patch".to_owned()],
        deny: vec![],
        approval,
    });
    let mut catalog = AgentCatalog::new();
    let agent_ref = catalog.register(spec).expect("register");
    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(ShellTool::new())).expect("shell");
    tools
        .register(Arc::new(ApplyPatchTool::new()))
        .expect("patch");
    let agent = catalog
        .resolve(&agent_ref, &providers, Arc::new(tools), 0)
        .expect("resolve");
    let providers: Arc<dyn crate::agent::ProviderResolver> = Arc::new(providers);

    let session_spec = openbot_core::SessionSpec::new(agent_ref, dir.path().to_path_buf());
    let recovery = recovery.unwrap_or_else(|| RecoveredSession {
        state: SessionState::new(Vec::new(), 0, SessionStatus::Idle),
        interrupted: Vec::new(),
    });
    let bus = EventBus::default();
    let actor = SessionActor::spawn(SessionInit {
        id: session_id.clone(),
        spec: session_spec,
        agent,
        log: log.clone(),
        bus: bus.clone(),
        clock: Arc::new(openbot_core::SystemClock),
        providers,
        recovery,
        config,
        host: None,
        depth: 0,
        memory: None,
    });
    Harness {
        _dir: dir,
        actor,
        bus,
        log,
        session_id,
        model,
    }
}

pub(crate) fn fast_config() -> SessionConfig {
    SessionConfig {
        approval_timeout_ms: 200,
        worker: WorkerConfig {
            max_retries: 0,
            retry_base_ms: 1,
        },
        ..SessionConfig::default()
    }
}

pub(crate) async fn send(harness: &Harness, text: &str) -> Accepted {
    harness
        .actor
        .ask(EnqueueTurn::text(text, ClientMsgId::generate()))
        .await
        .expect("enqueue accepted")
        .result
        .expect("enqueue result")
}

pub(crate) async fn collect_until<F>(
    rx: &mut Receiver<openbot_core::SessionStreamEvent>,
    session: &openbot_core::SessionId,
    mut done: F,
) -> Vec<openbot_core::EventEnvelope>
where
    F: FnMut(&openbot_core::EventEnvelope) -> bool,
{
    let future = async {
        let mut events = Vec::new();
        loop {
            match rx.recv().await {
                Ok(openbot_core::SessionStreamEvent::Durable { event })
                    if &event.session_id == session =>
                {
                    let finished = done(&event);
                    events.push(*event);
                    if finished {
                        return events;
                    }
                }
                Ok(_) => continue,
                Err(error) => panic!("event bus closed: {error}"),
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(5), future)
        .await
        .expect("timed out waiting for event")
}

pub(crate) fn is_terminal(event: &openbot_core::EventEnvelope) -> bool {
    event.payload.is_terminal()
}

pub(crate) async fn snapshot(harness: &Harness) -> SessionSnapshot {
    harness.actor.ask(QueryRequest).await.expect("query")
}
