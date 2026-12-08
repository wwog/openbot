use std::sync::Arc;
use std::time::Duration;

use openbot_core::{
    AgentId, ApprovalPolicy, ClientMsgId, EventEnvelope, EventPayload, ModelRef, PromptPlan,
    SessionId, SessionRecord, SessionStatus, ToolPolicy, TraceId, TurnId,
};
use openbot_store::{FileSessionLog, FileSessionRecordStore, SessionLog, SessionRecordStore};
use openbot_testkit::fake_model::{
    FakeExchange, FakeModelProvider, fake_capabilities, response_with_text,
};
use openbot_tools::ToolRegistry;

use super::*;
use crate::session::{EnqueueTurn, SessionConfig, WorkerConfig};

fn make_agent() -> openbot_core::AgentSpec {
    openbot_core::AgentSpec::new(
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
    })
}

#[tokio::test]
async fn kill9_partial_tail_is_truncated_inflight_interrupted_and_legacy_schema_replays() {
    let dir = tempfile::tempdir().expect("tempdir");
    let session_id = SessionId::from_string("sess_crash");
    let turn_id = TurnId::from_string("turn_crash");
    let trace = TraceId::from_string("trace_crash");
    let agent = make_agent();
    let spec = SessionSpec::new(agent.agent_ref(), dir.path().to_path_buf());
    let record = SessionRecord {
        id: session_id.clone(),
        spec: spec.clone(),
        status: SessionStatus::Active,
        created_at_ms: 1,
    };
    let records = Arc::new(FileSessionRecordStore::new(dir.path()));
    records.put(&record).await.expect("record");

    let log_path = dir
        .path()
        .join("sessions")
        .join(session_id.as_str())
        .join("events.jsonl");
    std::fs::create_dir_all(log_path.parent().expect("parent")).expect("mkdir");
    let mut seeded = [
        EventEnvelope::new(
            session_id.clone(),
            1,
            trace.clone(),
            1,
            None,
            EventPayload::SessionCreated {
                agent_id: agent.id.clone(),
                agent_version: agent.version,
                cwd: dir.path().to_path_buf(),
            },
        ),
        EventEnvelope::new(
            session_id.clone(),
            2,
            trace.clone(),
            2,
            Some(turn_id.clone()),
            EventPayload::UserInput {
                client_msg_id: ClientMsgId::from_string("cmsg_crash"),
                parts: vec![openbot_model::ContentPart::Text("in flight".to_owned())],
            },
        ),
        EventEnvelope::new(
            session_id.clone(),
            3,
            trace.clone(),
            3,
            Some(turn_id.clone()),
            EventPayload::TurnQueued {
                kind: openbot_core::TurnKind::AgentRun,
            },
        ),
        EventEnvelope::new(
            session_id.clone(),
            4,
            trace,
            4,
            Some(turn_id.clone()),
            EventPayload::TurnStarted {
                epoch: 1,
                agent_version: 1,
                model: "fake-model".to_owned(),
                provider: Some("fake".to_owned()),
            },
        ),
    ];
    // 模拟升级前写入的 v1 事件；当前二进制必须能 upcast 后 replay。
    seeded[3].v = 1;
    let mut raw = seeded
        .iter()
        .map(|event| serde_json::to_string(event).expect("json"))
        .collect::<Vec<_>>()
        .join("\n");
    raw.push('\n');
    // kill -9 可能留下半条记录。
    raw.push_str(
        "{\"v\":2,\"session_id\":\"sess_crash\",\"seq\":5,\"marker\":\"partial-recovery-marker\"",
    );
    std::fs::write(&log_path, raw).expect("seed log");

    let model = Arc::new(FakeModelProvider::new(
        fake_capabilities(),
        vec![FakeExchange::completed(response_with_text("after restart"))],
    ));
    let mut providers = crate::agent::StaticProviderResolver::new();
    providers.register("fake", "fake-model", model);
    let log = Arc::new(FileSessionLog::new(dir.path()));
    let bus = EventBus::default();
    let supervisor = SupervisorActor::spawn(SupervisorInit {
        log: log.clone(),
        records,
        bus: bus.clone(),
        clock: Arc::new(openbot_core::SystemClock),
        providers: Arc::new(providers),
        tools: Arc::new(ToolRegistry::new()),
        config: SessionConfig {
            approval_timeout_ms: 1_000,
            worker: WorkerConfig {
                max_retries: 0,
                retry_base_ms: 1,
            },
            ..SessionConfig::default()
        },
        initial_agents: vec![agent],
        initial_records: vec![record],
        bots: SupervisorBots::default(),
        projects: None,
    });

    let mut restored = false;
    for _ in 0..300 {
        if supervisor
            .ask(GetSession {
                session_id: session_id.clone(),
            })
            .await
            .expect("get")
            .is_some()
        {
            restored = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(restored, "session must restore after crash");

    let mut interrupted = false;
    let mut events = Vec::new();
    for _ in 0..300 {
        events = log.read_all(&session_id).await.expect("read");
        if events.iter().any(|event| {
            event.turn_id.as_ref() == Some(&turn_id)
                && matches!(event.payload, EventPayload::TurnInterrupted { .. })
        }) {
            interrupted = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(interrupted, "in-flight turn must be interrupted on replay");
    assert!(
        events
            .iter()
            .all(|event| event.v == openbot_core::EVENT_SCHEMA_VERSION),
        "legacy v1 event must be upcast on read"
    );
    assert_eq!(
        events.iter().map(|event| event.seq).collect::<Vec<_>>(),
        (1..=u64::try_from(events.len()).expect("len")).collect::<Vec<_>>()
    );
    let raw_content = String::from_utf8_lossy(&std::fs::read(&log_path).expect("raw")).into_owned();
    assert!(
        !raw_content.contains("partial-recovery-marker"),
        "partial tail must be truncated; raw={raw_content}"
    );

    let handle = supervisor
        .ask(GetSessionHandle {
            session_id: session_id.clone(),
        })
        .await
        .expect("handle")
        .expect("restored");
    let snapshot = handle.query().await.expect("query");
    assert_eq!(snapshot.status, SessionStatus::Idle);
    assert!(!snapshot.drained);

    let mut rx = bus.subscribe();
    handle
        .enqueue(EnqueueTurn::text("after crash", ClientMsgId::generate()))
        .await
        .expect("enqueue");
    let terminal = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let openbot_core::SessionStreamEvent::Durable { event } =
                rx.recv().await.expect("event")
                && event.session_id == session_id
                && event.payload.is_terminal()
            {
                return event;
            }
        }
    })
    .await
    .expect("terminal timeout");
    let EventPayload::TurnCompleted { final_text, .. } = terminal.payload else {
        panic!("expected completed after recovery");
    };
    assert_eq!(final_text, "after restart");
}
