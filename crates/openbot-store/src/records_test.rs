use openbot_core::{AgentId, AgentRef, SessionSpec};

use super::*;

fn record(id: &str, created_at_ms: u64) -> SessionRecord {
    SessionRecord {
        id: SessionId::from_string(id),
        spec: SessionSpec::new(
            AgentRef::new(AgentId::from_string("coder"), 1),
            PathBuf::from("/tmp/work"),
        ),
        status: SessionStatus::Creating,
        created_at_ms,
    }
}

#[tokio::test]
async fn memory_store_roundtrips_and_updates_status() {
    let store = MemorySessionRecordStore::new();
    let mut first = record("sess_1", 10);
    store.put(&first).await.expect("put");
    assert_eq!(
        store.get(&first.id).await.expect("get"),
        Some(first.clone())
    );
    first.status = SessionStatus::Active;
    store.put(&first).await.expect("put overwrite");
    store
        .update_status(&first.id, SessionStatus::Archived)
        .await
        .expect("status");
    let loaded = store.get(&first.id).await.expect("get").expect("exists");
    assert_eq!(loaded.status, SessionStatus::Archived);
}

#[tokio::test]
async fn memory_store_lists_in_creation_order() {
    let store = MemorySessionRecordStore::new();
    store.put(&record("sess_b", 20)).await.expect("put");
    store.put(&record("sess_a", 10)).await.expect("put");
    let ids = store
        .list()
        .await
        .expect("list")
        .into_iter()
        .map(|record| record.id.to_string())
        .collect::<Vec<_>>();
    assert_eq!(ids, vec!["sess_a", "sess_b"]);
}

#[tokio::test]
async fn unknown_status_update_fails() {
    let store = MemorySessionRecordStore::new();
    let err = store
        .update_status(&SessionId::from_string("missing"), SessionStatus::Active)
        .await
        .expect_err("unknown session");
    assert!(matches!(err, RecordError::Invalid(_)));
}

#[tokio::test]
async fn file_store_survives_reopen() {
    let dir = tempfile::tempdir().expect("tempdir");
    {
        let store = FileSessionRecordStore::new(dir.path());
        store.put(&record("sess_1", 10)).await.expect("put");
    }
    let reopened = FileSessionRecordStore::new(dir.path());
    let loaded = reopened
        .get(&SessionId::from_string("sess_1"))
        .await
        .expect("get")
        .expect("exists");
    assert_eq!(loaded.status, SessionStatus::Creating);
    reopened
        .update_status(&loaded.id, SessionStatus::Active)
        .await
        .expect("update");
    assert_eq!(reopened.list().await.expect("list").len(), 1);
}

#[tokio::test]
async fn corrupt_record_is_reported() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir
        .path()
        .join("sessions")
        .join("sess_1")
        .join("record.json");
    std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    std::fs::write(&path, b"{not json").expect("write");
    let store = FileSessionRecordStore::new(dir.path());
    let err = store
        .get(&SessionId::from_string("sess_1"))
        .await
        .expect_err("corrupt record");
    assert!(matches!(err, RecordError::Invalid(_)));
}

#[tokio::test]
async fn unsafe_id_is_rejected() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = FileSessionRecordStore::new(dir.path());
    let err = store
        .put(&record("../evil", 1))
        .await
        .expect_err("path traversal");
    assert!(matches!(err, RecordError::UnsafeSessionId(_)));
}
