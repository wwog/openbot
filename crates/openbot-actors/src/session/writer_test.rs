use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use openbot_core::{EventPayload, SessionId, SystemClock, TraceId, TurnId};
use openbot_store::{LogError, MemorySessionLog, SessionLog};
use tokio::sync::mpsc::unbounded_channel;

use super::*;

fn session() -> SessionId {
    SessionId::from_string("sess_1")
}

fn event(seq: u64) -> openbot_core::EventEnvelope {
    openbot_core::EventEnvelope::new(
        session(),
        seq,
        TraceId::from_string("trace_1"),
        1,
        None,
        EventPayload::SessionArchived,
    )
}

fn draft() -> EventDraft {
    EventDraft::new(
        EventPayload::SessionArchived,
        Some(TurnId::from_string("turn_1")),
        TraceId::from_string("trace_1"),
    )
}

#[tokio::test]
async fn assigns_sequential_seq_persists_then_publishes() {
    let log = Arc::new(MemorySessionLog::new());
    let bus = EventBus::new(16);
    let mut bus_rx = bus.subscribe();
    let (notice_tx, mut notice_rx) = unbounded_channel();
    let writer = spawn_writer(
        session(),
        0,
        log.clone(),
        bus,
        Arc::new(SystemClock),
        notice_tx,
    );

    assert!(writer.append(vec![draft(), draft()], vec![TurnId::from_string("turn_1")]));
    let notice = tokio::time::timeout(Duration::from_secs(1), notice_rx.recv())
        .await
        .expect("notice timeout")
        .expect("notice");
    match notice {
        WriterNotice::Committed { seq, turns } => {
            assert_eq!(seq, 2);
            assert_eq!(turns, vec![TurnId::from_string("turn_1")]);
        }
        WriterNotice::Failed { message } => panic!("unexpected writer failure: {message}"),
    }

    let events = log.read_all(&session()).await.expect("read");
    assert_eq!(
        events.iter().map(|event| event.seq).collect::<Vec<_>>(),
        vec![1, 2]
    );
    for seq in 1..=2 {
        let event = tokio::time::timeout(Duration::from_secs(1), bus_rx.recv())
            .await
            .expect("bus timeout")
            .expect("bus event");
        assert_eq!(event.durable_seq(), Some(seq));
    }
}

#[tokio::test]
async fn concurrent_appends_still_get_contiguous_seq() {
    let log = Arc::new(MemorySessionLog::new());
    let (notice_tx, mut notice_rx) = unbounded_channel();
    let writer = spawn_writer(
        session(),
        0,
        log.clone(),
        EventBus::new(16),
        Arc::new(SystemClock),
        notice_tx,
    );
    for _ in 0..3 {
        assert!(writer.append(vec![draft()], Vec::new()));
    }
    let mut last = 0;
    while last < 3 {
        match tokio::time::timeout(Duration::from_secs(1), notice_rx.recv())
            .await
            .expect("notice timeout")
            .expect("notice")
        {
            WriterNotice::Committed { seq, .. } => last = seq,
            WriterNotice::Failed { message } => panic!("unexpected failure: {message}"),
        }
    }
    let events = log.read_all(&session()).await.expect("read");
    assert_eq!(events.len(), 3);
    assert_eq!(
        events.iter().map(|event| event.seq).collect::<Vec<_>>(),
        vec![1, 2, 3]
    );
}

#[tokio::test]
async fn seq_continues_from_recovery_offset() {
    let log = Arc::new(MemorySessionLog::new());
    let seed = (1..=10).map(event).collect::<Vec<_>>();
    log.append(&session(), &seed).await.expect("seed");
    let (notice_tx, mut notice_rx) = unbounded_channel();
    let writer = spawn_writer(
        session(),
        10,
        log.clone(),
        EventBus::new(16),
        Arc::new(SystemClock),
        notice_tx,
    );
    writer.append(vec![draft()], Vec::new());
    let notice = notice_rx.recv().await.expect("notice");
    assert!(matches!(notice, WriterNotice::Committed { seq: 11, .. }));
}

struct FailingLog;

#[async_trait]
impl SessionLog for FailingLog {
    async fn last_seq(&self, _session: &SessionId) -> Result<u64, LogError> {
        Ok(0)
    }

    async fn append(
        &self,
        _session: &SessionId,
        _events: &[openbot_core::EventEnvelope],
    ) -> Result<(), LogError> {
        Err(LogError::Io("disk full".to_owned()))
    }

    async fn read_from(
        &self,
        _session: &SessionId,
        _from_seq: u64,
    ) -> Result<Vec<openbot_core::EventEnvelope>, LogError> {
        Ok(Vec::new())
    }
}

#[tokio::test]
async fn append_failure_is_reported_and_writer_stops() {
    let (notice_tx, mut notice_rx) = unbounded_channel();
    let writer = spawn_writer(
        session(),
        0,
        Arc::new(FailingLog),
        EventBus::new(16),
        Arc::new(SystemClock),
        notice_tx,
    );
    writer.append(vec![draft()], Vec::new());
    let notice = notice_rx.recv().await.expect("notice");
    assert!(matches!(notice, WriterNotice::Failed { .. }));
    assert!(writer.is_closed());
}

#[tokio::test]
async fn shutdown_is_ordered_after_pending_appends() {
    let log = Arc::new(MemorySessionLog::new());
    let (notice_tx, mut notice_rx) = unbounded_channel();
    let writer = spawn_writer(
        session(),
        0,
        log.clone(),
        EventBus::new(16),
        Arc::new(SystemClock),
        notice_tx,
    );
    writer.append(vec![draft()], Vec::new());
    writer.shutdown();
    let _ = notice_rx.recv().await.expect("notice");
    for _ in 0..100 {
        if writer.is_closed() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    assert!(writer.is_closed());
    assert_eq!(log.read_all(&session()).await.expect("read").len(), 1);
}

#[tokio::test]
async fn flush_ack_waits_for_persisted_batch() {
    let log = Arc::new(MemorySessionLog::new());
    let (notice_tx, mut notice_rx) = unbounded_channel();
    let writer = spawn_writer(
        session(),
        0,
        log.clone(),
        EventBus::new(16),
        Arc::new(SystemClock),
        notice_tx,
    );
    writer.append(vec![draft()], Vec::new());
    let flush = writer.flush().expect("flush receiver");
    assert!(flush.await.expect("flush ack").is_ok());
    let _ = notice_rx.recv().await.expect("commit notice");
    assert_eq!(log.read_all(&session()).await.expect("read").len(), 1);
}
