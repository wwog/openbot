use std::io::Write as _;

use openbot_core::{ClientMsgId, EventPayload, TraceId};
use openbot_model::ContentPart;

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

fn user_event(seq: u64, text: &str) -> EventEnvelope {
    EventEnvelope::new(
        session(),
        seq,
        TraceId::from_string("trace_1"),
        1_000 + seq,
        None,
        EventPayload::UserInput {
            client_msg_id: ClientMsgId::from_string(format!("cmsg_{seq}")),
            parts: vec![
                ContentPart::Text(text.to_owned()),
                ContentPart::Image(openbot_model::ImageContent {
                    media_type: "image/png".to_owned(),
                    source: openbot_model::ImageSource::Url("https://example.com/a.png".to_owned()),
                }),
            ],
        },
    )
}

fn log_path(root: &std::path::Path) -> PathBuf {
    root.join("sessions").join("sess_1").join(LOG_FILE)
}

#[tokio::test]
async fn file_log_survives_reopen_and_keeps_seq() {
    let dir = tempfile::tempdir().expect("tempdir");
    {
        let log = FileSessionLog::new(dir.path());
        log.append(&session(), &[event(1), event(2)])
            .await
            .expect("append");
        assert_eq!(log.last_seq(&session()).await.expect("last"), 2);
    }
    let reopened = FileSessionLog::new(dir.path());
    assert_eq!(reopened.last_seq(&session()).await.expect("last"), 2);
    let events = reopened.read_all(&session()).await.expect("read");
    assert_eq!(events, vec![event(1), event(2)]);
}

#[tokio::test]
async fn partial_tail_is_ignored_and_next_append_continues() {
    let dir = tempfile::tempdir().expect("tempdir");
    {
        let log = FileSessionLog::new(dir.path());
        log.append(&session(), &[event(1), event(2)])
            .await
            .expect("append");
    }
    let path = log_path(dir.path());
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .expect("open raw");
    file.write_all(b"{\"v\":1,\"session_id\":\"sess_1\"")
        .expect("write partial");
    file.flush().expect("flush");

    let reopened = FileSessionLog::new(dir.path());
    assert_eq!(reopened.last_seq(&session()).await.expect("last"), 2);
    assert_eq!(reopened.read_all(&session()).await.expect("read").len(), 2);
    reopened
        .append(&session(), &[event(3)])
        .await
        .expect("append after partial tail");
    assert_eq!(reopened.read_all(&session()).await.expect("read").len(), 3);
}

#[tokio::test]
async fn corrupt_middle_line_is_an_error_not_a_silent_truncation() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir_all(dir.path().join("sessions").join("sess_1")).expect("mkdir");
    let path = log_path(dir.path());
    let line1 = serde_json::to_string(&event(1)).expect("json");
    let line3 = serde_json::to_string(&event(3)).expect("json");
    std::fs::write(&path, format!("{line1}\nnot json\n{line3}\n")).expect("write");

    let log = FileSessionLog::new(dir.path());
    let err = log.read_all(&session()).await.expect_err("must fail");
    assert!(matches!(err, LogError::Corrupt { line: 2, .. }));
}

#[tokio::test]
async fn sequence_gap_across_reopen_is_rejected() {
    let dir = tempfile::tempdir().expect("tempdir");
    {
        let log = FileSessionLog::new(dir.path());
        log.append(&session(), &[event(1), event(2)])
            .await
            .expect("append");
    }
    let reopened = FileSessionLog::new(dir.path());
    let err = reopened
        .append(&session(), &[event(4)])
        .await
        .expect_err("gap must fail");
    assert!(matches!(
        err,
        LogError::Sequence {
            expected: 3,
            actual: 4
        }
    ));
}

#[tokio::test]
async fn unsafe_session_id_cannot_escape_root() {
    let dir = tempfile::tempdir().expect("tempdir");
    let log = FileSessionLog::new(dir.path());
    let unsafe_id = SessionId::from_string("../evil");
    let err = log
        .append(&unsafe_id, &[event(1)])
        .await
        .expect_err("path traversal must fail");
    assert!(matches!(err, LogError::UnsafeSessionId(_)));
}

#[tokio::test]
async fn user_input_with_image_roundtrips_through_jsonl() {
    let dir = tempfile::tempdir().expect("tempdir");
    {
        let log = FileSessionLog::new(dir.path());
        log.append(&session(), &[user_event(1, "hello")])
            .await
            .expect("append");
    }
    let reopened = FileSessionLog::new(dir.path());
    let events = reopened.read_all(&session()).await.expect("read");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].payload, user_event(1, "hello").payload);
}
