use openbot_core::{
    AgentId, CancelReason, ClientMsgId, EventEnvelope, EventPayload, TraceId, TurnUsage,
};
use openbot_model::{ContentPart, ModelItem};
use openbot_store::MemorySessionLog;
use openbot_testkit::fake_model::response_with_text;

use super::*;

fn session() -> SessionId {
    SessionId::from_string("sess_1")
}

fn event(seq: u64, turn: Option<u64>, payload: EventPayload) -> EventEnvelope {
    EventEnvelope::new(
        session(),
        seq,
        TraceId::from_string("trace_1"),
        1_000 + seq,
        turn.map(|turn| TurnId::from_string(format!("turn_{turn}"))),
        payload,
    )
}

fn user(seq: u64, turn: u64, text: &str) -> EventEnvelope {
    event(
        seq,
        Some(turn),
        EventPayload::UserInput {
            client_msg_id: ClientMsgId::from_string(format!("cmsg_{seq}")),
            parts: vec![ContentPart::Text(text.to_owned())],
        },
    )
}

fn queued(seq: u64, turn: u64) -> EventEnvelope {
    event(
        seq,
        Some(turn),
        EventPayload::TurnQueued {
            kind: openbot_core::TurnKind::AgentRun,
        },
    )
}

fn started(seq: u64, turn: u64) -> EventEnvelope {
    event(
        seq,
        Some(turn),
        EventPayload::TurnStarted {
            epoch: turn,
            agent_version: 1,
            model: "fake".to_owned(),
            provider: Some("fake".to_owned()),
        },
    )
}

#[tokio::test]
async fn rebuilds_history_and_marks_unfinished_turns_interrupted() {
    let log = MemorySessionLog::new();
    let assistant = response_with_text("hello back");
    let events = vec![
        event(
            1,
            None,
            EventPayload::SessionCreated {
                agent_id: AgentId::from_string("coder"),
                agent_version: 1,
                cwd: std::path::PathBuf::from("/tmp"),
            },
        ),
        user(2, 1, "hello"),
        queued(3, 1),
        started(4, 1),
        event(
            5,
            Some(1),
            EventPayload::AssistantStep {
                step: 1,
                response: Box::new(assistant),
            },
        ),
        user(6, 2, "second"),
        queued(7, 2),
        started(8, 2),
        event(
            9,
            Some(1),
            EventPayload::TurnCancelled {
                reason: CancelReason::User,
                usage: TurnUsage::default(),
            },
        ),
    ];
    log.append(&session(), &events).await.expect("append");
    let recovered = recover(&log, &session()).await.expect("recover");
    assert_eq!(recovered.state.last_seq, 9);
    assert_eq!(recovered.interrupted, vec![TurnId::from_string("turn_2")]);
    assert_eq!(recovered.state.status, SessionStatus::Idle);
    assert!(matches!(recovered.state.history[0], ModelItem::User { .. }));
    assert!(matches!(
        recovered.state.history[1],
        ModelItem::Assistant { .. }
    ));
    assert_eq!(
        recovered.state.history.last(),
        Some(&ModelItem::User {
            parts: vec![ContentPart::Text("second".to_owned())]
        })
    );
}

#[tokio::test]
async fn archived_session_is_recovered_as_archived() {
    let log = MemorySessionLog::new();
    log.append(
        &session(),
        &[
            user(1, 1, "hi"),
            event(2, None, EventPayload::SessionArchived),
        ],
    )
    .await
    .expect("append");
    let recovered = recover(&log, &session()).await.expect("recover");
    assert_eq!(recovered.state.status, SessionStatus::Archived);
    assert!(recovered.interrupted.is_empty());
}

#[tokio::test]
async fn corrupt_log_prevents_recovery() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir
        .path()
        .join("sessions")
        .join("sess_1")
        .join("events.jsonl");
    std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    let first = serde_json::to_string(&user(1, 1, "hi")).expect("json");
    let third = serde_json::to_string(&user(3, 1, "later")).expect("json");
    std::fs::write(&path, format!("{first}\nnot json\n{third}\n")).expect("write");

    let log = openbot_store::FileSessionLog::new(dir.path());
    let err = recover(&log, &session()).await.expect_err("corrupt");
    assert!(matches!(err, LogError::Corrupt { line: 2, .. }));
}
