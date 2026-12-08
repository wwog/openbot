//! 远端 placement 的命令/事件代理契约：本地 handle → NodePeer → 远端 Supervisor，
//! 远端事件镜像回本地 log/bus，供 gateway/A2A 的本地读取路径使用。

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use kameo::actor::{ActorRef, Spawn};
use openbot_core::{
    AgentId, ApprovalPolicy, CancelReason, ClientMsgId, EventEnvelope, ModelRef, PromptPlan,
    SessionId, SessionSpec, SessionStatus, SessionStreamEvent, SystemClock, ToolPolicy,
};
use openbot_store::{MemorySessionLog, MemorySessionRecordStore};
use openbot_testkit::fake_model::{
    FakeExchange, FakeModelProvider, fake_capabilities, response_with_text,
    response_with_tool_calls,
};
use openbot_tools::{ShellTool, ToolRegistry};

use super::*;
use crate::node::remote::RemoteNodeService;
use crate::node::{
    EventAck, EventBatch, HeartbeatAck, MemoryEventSink, NodeError, NodePeer, RemoteCommandAck,
    RemoteCommandEnvelope, SupervisorNodeService,
};
use crate::session::{EnqueueTurn, SessionHandle};

struct RemoteSetup {
    supervisor: ActorRef<SupervisorActor>,
    log: Arc<MemorySessionLog>,
    model: Arc<FakeModelProvider>,
    agent: AgentRef,
    cwd: std::path::PathBuf,
}

async fn remote_supervisor(exchanges: Vec<FakeExchange>, approval: ApprovalPolicy) -> RemoteSetup {
    let dir = tempfile::tempdir().expect("tempdir");
    let model = Arc::new(FakeModelProvider::new(fake_capabilities(), exchanges));
    let mut providers = crate::agent::StaticProviderResolver::new();
    providers.register("fake", "fake-model", model.clone());
    let spec = AgentSpec::new(
        AgentId::from_string("coder"),
        1,
        ModelRef::new("fake", "fake-model"),
        PromptPlan {
            system: vec!["be precise".to_owned()],
            project_instructions: None,
        },
    )
    .with_tools(ToolPolicy {
        allow: vec!["shell".to_owned()],
        deny: Vec::new(),
        approval,
    });
    let agent = spec.agent_ref();
    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(ShellTool::new())).unwrap();
    let log = Arc::new(MemorySessionLog::new());
    let bus = EventBus::default();
    let supervisor = SupervisorActor::spawn(SupervisorInit {
        log: log.clone(),
        records: Arc::new(MemorySessionRecordStore::new()),
        bus: bus.clone(),
        clock: Arc::new(SystemClock),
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
    RemoteSetup {
        supervisor,
        log,
        model,
        agent,
        cwd: dir.path().to_path_buf(),
    }
}

struct InProcessPeer {
    service: Arc<SupervisorNodeService>,
}

#[async_trait]
impl NodePeer for InProcessPeer {
    async fn heartbeat(&self, _node_id: &NodeId, at_ms: u64) -> Result<HeartbeatAck, NodeError> {
        self.service
            .heartbeat(&NodeId::from_string("peer"), at_ms)
            .await
    }

    async fn execute(
        &self,
        envelope: RemoteCommandEnvelope,
    ) -> Result<RemoteCommandAck, NodeError> {
        self.service.execute(&envelope).await
    }

    async fn deliver(&self, batch: EventBatch) -> Result<EventAck, NodeError> {
        self.service.deliver(&batch).await
    }
}

async fn local_supervisor() -> (ActorRef<SupervisorActor>, Arc<MemorySessionLog>, EventBus) {
    let log = Arc::new(MemorySessionLog::new());
    let bus = EventBus::default();
    let supervisor = SupervisorActor::spawn(SupervisorInit {
        log: log.clone(),
        records: Arc::new(MemorySessionRecordStore::new()),
        bus: bus.clone(),
        clock: Arc::new(SystemClock),
        providers: Arc::new(crate::agent::StaticProviderResolver::new()),
        tools: Arc::new(ToolRegistry::new()),
        config: SessionConfig::default(),
        initial_agents: Vec::new(),
        initial_records: Vec::new(),
        bots: SupervisorBots::default(),
        projects: None,
    });
    (supervisor, log, bus)
}

async fn place(
    local: &ActorRef<SupervisorActor>,
    remote: &RemoteSetup,
) -> (SessionId, SessionHandle) {
    let node = NodeId::from_string("worker-1");
    let service = Arc::new(SupervisorNodeService::new(
        remote.supervisor.clone(),
        Arc::new(SystemClock),
        15_000,
        Arc::new(MemoryEventSink::new()),
        remote.log.clone(),
    ));
    local
        .ask(RegisterNode {
            node_id: node.clone(),
            peer: Arc::new(InProcessPeer { service }),
        })
        .await
        .expect("register node");
    let spec =
        SessionSpec::new(remote.agent.clone(), remote.cwd.clone()).with_client_key("remote-proxy");
    let info = local
        .ask(EnsureSessionOnNode { spec, node })
        .await
        .expect("place")
        .result
        .expect("placed");
    let handle = local
        .ask(GetSessionHandle {
            session_id: info.session_id.clone(),
        })
        .await
        .expect("handle")
        .expect("exists");
    (info.session_id, handle)
}

async fn wait_status(
    local: &ActorRef<SupervisorActor>,
    session_id: &SessionId,
    expected: SessionStatus,
) {
    for _ in 0..300 {
        let info = local
            .ask(GetSession {
                session_id: session_id.clone(),
            })
            .await
            .expect("get session")
            .expect("session exists");
        if info.status == expected {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("status did not reach {expected:?}");
}

async fn wait_terminal(
    rx: &mut tokio::sync::broadcast::Receiver<SessionStreamEvent>,
    session: &SessionId,
) -> EventEnvelope {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let SessionStreamEvent::Durable { event } = rx.recv().await.expect("event") else {
                continue;
            };
            if event.session_id == *session && event.payload.is_terminal() {
                return *event;
            }
        }
    })
    .await
    .expect("terminal event")
}

#[tokio::test]
async fn remote_session_commands_and_events_are_proxied_through_local_gateway_paths() {
    let call = openbot_model::ModelToolCall {
        id: "call_remote_proxy".to_owned(),
        name: "shell".to_owned(),
        arguments: r#"{"command":"printf proxied"}"#.to_owned(),
    };
    let remote = remote_supervisor(
        vec![
            FakeExchange::completed(response_with_tool_calls(vec![call])),
            FakeExchange::completed(response_with_text("remote proxied")),
        ],
        ApprovalPolicy::Always,
    )
    .await;
    let (local, local_log, local_bus) = local_supervisor().await;
    let (session_id, handle) = place(&local, &remote).await;
    assert!(handle.is_remote());

    let mut rx = local_bus.subscribe();
    handle
        .enqueue(EnqueueTurn::text("run remote", ClientMsgId::generate()))
        .await
        .expect("enqueue remote");

    let mut pending = None;
    for _ in 0..200 {
        let snapshot = handle.query().await.expect("query remote");
        if let Some(approval) = snapshot.pending_approvals.first() {
            pending = Some(approval.approval_id.clone());
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let approval_id = pending.expect("remote approval");
    // 远端 TurnStarted 镜像后，本地摘要应变为 Active，供会话列表正确显示。
    wait_status(&local, &session_id, SessionStatus::Active).await;
    handle
        .resolve_approval(approval_id, openbot_core::ApprovalDecision::Approve, None)
        .await
        .expect("resolve remote");

    let terminal = wait_terminal(&mut rx, &session_id).await;
    assert!(matches!(
        terminal.payload,
        openbot_core::EventPayload::TurnCompleted { .. }
    ));
    assert_eq!(remote.model.requests().len(), 2);
    wait_status(&local, &session_id, SessionStatus::Idle).await;

    // 事件镜像必须写入本地 log，gateway SSE/A2A 读取同一份数据。
    let mirrored = local_log.read_all(&session_id).await.expect("mirror log");
    assert!(mirrored.iter().any(|event| matches!(
        event.payload,
        openbot_core::EventPayload::TurnCompleted { .. }
    )));
    let remote_events = remote.log.read_all(&session_id).await.expect("remote log");
    assert_eq!(
        mirrored.last().map(|event| event.seq),
        remote_events.last().map(|event| event.seq)
    );
}

#[tokio::test]
async fn remote_cancel_is_forwarded_and_terminal_event_is_mirrored() {
    let remote = remote_supervisor(vec![FakeExchange::Hang], ApprovalPolicy::Never).await;
    let (local, local_log, local_bus) = local_supervisor().await;
    let (session_id, handle) = place(&local, &remote).await;
    let mut rx = local_bus.subscribe();

    handle
        .enqueue(EnqueueTurn::text("hang remote", ClientMsgId::generate()))
        .await
        .expect("enqueue remote");
    for _ in 0..200 {
        let snapshot = handle.query().await.expect("query");
        if snapshot.active_turn.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let ack = handle
        .cancel(None, Some(CancelReason::User))
        .await
        .expect("cancel remote");
    assert!(ack.cancelled_turn.is_some());

    let terminal = wait_terminal(&mut rx, &session_id).await;
    assert!(matches!(
        terminal.payload,
        openbot_core::EventPayload::TurnCancelled { .. }
    ));
    assert!(
        local_log
            .read_all(&session_id)
            .await
            .expect("mirror")
            .iter()
            .any(|event| matches!(
                event.payload,
                openbot_core::EventPayload::TurnCancelled { .. }
            ))
    );
}
