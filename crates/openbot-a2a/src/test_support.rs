//! A2A 测试装配：真实 Supervisor + FakeModel + Memory stores。
//! 只编译进 test；不依赖 server/gateway。

use std::sync::Arc;

use kameo::actor::{ActorRef, Spawn};
use openbot_actors::agent::StaticProviderResolver;
use openbot_actors::bus::EventBus;
use openbot_actors::session::SessionConfig;
use openbot_actors::supervisor::{SupervisorActor, SupervisorBots, SupervisorInit};
use openbot_core::{AgentId, ApprovalPolicy, ModelRef, PromptPlan, ToolPolicy};
use openbot_store::{MemorySessionLog, MemorySessionRecordStore};
use openbot_testkit::fake_model::{FakeExchange, FakeModelProvider, fake_capabilities};
use openbot_tools::ToolRegistry;

use a2a::types::Task as A2aTask;

use crate::card::agent_card;
use crate::service::A2aService;
use crate::store::MemoryTaskStore;

pub struct Fixture {
    pub _dir: tempfile::TempDir,
    pub service: A2aService,
    pub supervisor: ActorRef<SupervisorActor>,
    pub log: Arc<MemorySessionLog>,
    pub model: Arc<FakeModelProvider>,
}

pub async fn fixture(
    exchanges: Vec<FakeExchange>,
    approval: ApprovalPolicy,
    allow_tools: Vec<&str>,
) -> Fixture {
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
        allow: allow_tools.into_iter().map(str::to_owned).collect(),
        deny: Vec::new(),
        approval,
    });
    let agent = spec.agent_ref();
    let mut tools = ToolRegistry::new();
    tools
        .register(Arc::new(openbot_tools::ShellTool::new()))
        .expect("shell");
    let log = Arc::new(MemorySessionLog::new());
    let bus = EventBus::default();
    let supervisor = SupervisorActor::spawn(SupervisorInit {
        log: log.clone(),
        records: Arc::new(MemorySessionRecordStore::new()),
        bus: bus.clone(),
        clock: Arc::new(openbot_core::SystemClock),
        providers: Arc::new(providers),
        tools: Arc::new(tools),
        config: SessionConfig {
            approval_timeout_ms: 5_000,
            ..SessionConfig::default()
        },
        initial_agents: vec![spec],
        initial_records: Vec::new(),
        bots: SupervisorBots::default(),
        projects: None,
    });
    let service = A2aService::new(
        supervisor.clone(),
        log.clone(),
        bus.clone(),
        Arc::new(MemoryTaskStore::new()),
        Arc::new(openbot_core::SystemClock),
        agent.clone(),
        dir.path().to_path_buf(),
        agent_card(
            "OpenBot",
            "OpenBot coding agent",
            "http://127.0.0.1:8787/a2a",
            "0.1.0",
        ),
    );
    Fixture {
        _dir: dir,
        service,
        supervisor,
        log,
        model,
    }
}

pub async fn get_task(fixture: &Fixture, task: &A2aTask) -> A2aTask {
    fixture
        .service
        .get_task(&openbot_core::TurnId::from_string(task.id.clone()))
        .await
        .expect("get task")
}

pub async fn poll_state(
    fixture: &Fixture,
    task: &A2aTask,
    expected: a2a::types::TaskState,
) -> A2aTask {
    for _ in 0..500 {
        let current = get_task(fixture, task).await;
        if current.status.state == expected {
            return current;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("timed out waiting for task state {expected:?}");
}
