use openbot_core::{EventPayload, TraceId};

use super::*;

fn session() -> SessionId {
    SessionId::from_string("sess_1")
}

fn event(seq: u64) -> EventEnvelope {
    EventEnvelope::new(
        session(),
        seq,
        TraceId::from_string("trace_1"),
        1_000 + seq,
        None,
        EventPayload::SessionArchived,
    )
}

#[tokio::test]
async fn append_and_replay_keep_order() {
    let log = MemorySessionLog::new();
    log.append(&session(), &[event(1), event(2)])
        .await
        .expect("append");
    log.append(&session(), &[event(3)]).await.expect("append");
    assert_eq!(log.last_seq(&session()).await.expect("last"), 3);
    let all = log.read_all(&session()).await.expect("read");
    assert_eq!(all.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![1, 2, 3]);
    let tail = log.read_from(&session(), 2).await.expect("tail");
    assert_eq!(tail.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![2, 3]);
}

#[tokio::test]
async fn empty_log_and_empty_append_are_fine() {
    let log = MemorySessionLog::new();
    assert_eq!(log.last_seq(&session()).await.expect("last"), 0);
    log.append(&session(), &[]).await.expect("noop");
    assert!(log.read_all(&session()).await.expect("read").is_empty());
}

#[tokio::test]
async fn sequence_gap_is_rejected_without_writing() {
    let log = MemorySessionLog::new();
    log.append(&session(), &[event(1)]).await.expect("append");
    let err = log
        .append(&session(), &[event(3)])
        .await
        .expect_err("gap must fail");
    assert!(matches!(
        err,
        LogError::Sequence {
            expected: 2,
            actual: 3
        }
    ));
    assert_eq!(log.read_all(&session()).await.expect("read").len(), 1);
}

#[tokio::test]
async fn wrong_session_id_is_rejected() {
    let log = MemorySessionLog::new();
    let other = SessionId::from_string("sess_2");
    log.append(&session(), &[event(1)])
        .await
        .expect("first append");
    let foreign = EventEnvelope::new(
        other,
        2,
        TraceId::from_string("trace_1"),
        1,
        None,
        EventPayload::SessionArchived,
    );
    let err = log
        .append(&session(), &[foreign])
        .await
        .expect_err("foreign session must fail");
    assert!(matches!(err, LogError::Corrupt { .. }));
}

#[tokio::test]
async fn invalid_schema_version_is_rejected() {
    let log = MemorySessionLog::new();
    let mut bad = event(1);
    bad.v = 999;
    let err = log
        .append(&session(), &[bad])
        .await
        .expect_err("schema must fail");
    assert!(matches!(err, LogError::Schema { .. }));
}
