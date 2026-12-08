use std::sync::Arc;

use kameo::actor::Spawn;
use openbot_core::{
    AgentId, AgentRef, ApprovalPolicy, CommandId, EventEnvelope, EventPayload, ModelRef, NodeId,
    PromptPlan, SessionSpec, SystemClock, ToolPolicy, TraceId, TurnId, TurnUsage,
};
use openbot_store::{MemorySessionLog, MemorySessionRecordStore};
use openbot_testkit::fake_model::{FakeModelProvider, fake_capabilities};
use openbot_tools::ToolRegistry;

use super::*;
use crate::agent::StaticProviderResolver;
use crate::bus::EventBus;
use crate::session::SessionConfig;
use crate::supervisor::{ListSessions, SupervisorActor, SupervisorBots, SupervisorInit};

async fn service() -> SupervisorNodeService {
    let model = Arc::new(FakeModelProvider::new(fake_capabilities(), Vec::new()));
    let mut providers = StaticProviderResolver::new();
    providers.register("fake", "fake-model", model);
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
        allow: Vec::new(),
        deny: Vec::new(),
        approval: ApprovalPolicy::Never,
    });
    let log = Arc::new(MemorySessionLog::new());
    let supervisor = SupervisorActor::spawn(SupervisorInit {
        log: log.clone(),
        records: Arc::new(MemorySessionRecordStore::new()),
        bus: EventBus::default(),
        clock: Arc::new(SystemClock),
        providers: Arc::new(providers),
        tools: Arc::new(ToolRegistry::new()),
        config: SessionConfig::default(),
        initial_agents: vec![spec],
        initial_records: Vec::new(),
        bots: SupervisorBots::default(),
        projects: None,
    });
    SupervisorNodeService::new(
        supervisor,
        Arc::new(SystemClock),
        15_000,
        Arc::new(crate::node::MemoryEventSink::new()),
        log,
    )
}

fn spawn_command(id: &str) -> RemoteCommandEnvelope {
    RemoteCommandEnvelope {
        command_id: CommandId::from_string(id),
        command: RemoteCommand::SpawnSession {
            spec: SessionSpec::new(
                AgentRef::new(AgentId::from_string("coder"), 1),
                "/tmp".into(),
            )
            .with_client_key("remote-key"),
        },
    }
}

#[tokio::test]
async fn spawn_command_is_idempotent_and_delivery_is_deduped() {
    let service = service().await;
    let first = service
        .execute(&spawn_command("cmd_spawn"))
        .await
        .expect("spawn");
    let second = service
        .execute(&spawn_command("cmd_spawn"))
        .await
        .expect("duplicate");
    assert_eq!(first, second);
    let RemoteCommandResult::SessionCreated { session_id } = first.result else {
        panic!("expected session");
    };
    let sessions = service.supervisor.ask(ListSessions).await.expect("list");
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].session_id, session_id);

    let event = EventEnvelope::new(
        session_id.clone(),
        1,
        TraceId::from_string("trace"),
        1,
        Some(TurnId::from_string("turn")),
        EventPayload::TurnCompleted {
            stop: openbot_model::StopReason::EndTurn,
            usage: TurnUsage::default(),
            final_text: "done".to_owned(),
        },
    );
    let batch = EventBatch {
        subscription_id: 1,
        session_id: session_id.clone(),
        from_seq: 1,
        to_seq: 1,
        events: vec![event],
        terminal: true,
    };
    service.deliver(&batch).await.expect("deliver");
    service.deliver(&batch).await.expect("duplicate deliver");
    assert_eq!(service.events(&session_id).await.len(), 1);
    assert!(service.terminal_seen(&session_id).await);

    let ack = service
        .heartbeat(&NodeId::from_string("peer"), 100)
        .await
        .expect("heartbeat");
    assert!(ack.accepted);
    assert!(ack.lease_until_ms >= 100);
}

#[tokio::test]
async fn stop_command_is_idempotent() {
    let service = service().await;
    let spawn = spawn_command("cmd_spawn_stop");
    let RemoteCommandResult::SessionCreated { session_id } =
        service.execute(&spawn).await.expect("spawn").result
    else {
        panic!("expected session");
    };
    let stop = RemoteCommandEnvelope {
        command_id: CommandId::from_string("cmd_stop"),
        command: RemoteCommand::StopSession {
            session_id: session_id.clone(),
        },
    };
    let first = service.execute(&stop).await.expect("stop");
    let second = service.execute(&stop).await.expect("stop duplicate");
    assert_eq!(first, second);
    assert!(matches!(
        first.result,
        RemoteCommandResult::SessionStopped { .. }
    ));
}
