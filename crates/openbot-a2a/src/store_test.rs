use super::*;

fn record() -> TaskRecord {
    TaskRecord {
        task_id: TurnId::from_string("turn_1"),
        context_id: SessionId::from_string("sess_1"),
        message_id: ClientMsgId::from_string("msg_1"),
        created_at_ms: 10,
        input_text: "hello".to_owned(),
        last_state: TaskState::Submitted,
        updated_at_ms: 10,
    }
}

#[tokio::test]
async fn memory_store_maps_task_and_message() {
    let store = MemoryTaskStore::new();
    let (task, inserted) = store.insert(record()).await.expect("insert");
    assert!(inserted);
    assert_eq!(task.task_id.as_str(), "turn_1");
    assert_eq!(
        store
            .get_by_message(&ClientMsgId::from_string("msg_1"))
            .await
            .expect("by message"),
        Some(task.clone())
    );
    let (again, inserted) = store.insert(record()).await.expect("duplicate");
    assert!(!inserted);
    assert_eq!(again.task_id, task.task_id);
    store
        .update_state(&task.task_id, TaskState::Completed, 20)
        .await
        .expect("update");
    let loaded = store
        .get(&task.task_id)
        .await
        .expect("get")
        .expect("exists");
    assert_eq!(loaded.last_state, TaskState::Completed);
}

#[tokio::test]
async fn file_store_survives_restart_and_message_id_is_idempotent() {
    let dir = tempfile::tempdir().expect("tempdir");
    {
        let store = FileTaskStore::new(dir.path());
        let (_, inserted) = store.insert(record()).await.expect("insert");
        assert!(inserted);
        let (_, inserted) = store.insert(record()).await.expect("duplicate");
        assert!(!inserted);
        store
            .update_state(&TurnId::from_string("turn_1"), TaskState::Working, 30)
            .await
            .expect("update");
    }
    let reopened = FileTaskStore::new(dir.path());
    let task = reopened
        .get_by_message(&ClientMsgId::from_string("msg_1"))
        .await
        .expect("by message")
        .expect("exists");
    assert_eq!(task.task_id.as_str(), "turn_1");
    assert_eq!(task.last_state, TaskState::Working);
    let (_, inserted) = reopened.insert(record()).await.expect("duplicate");
    assert!(!inserted);
}

#[tokio::test]
async fn link_message_extends_task_lookup_idempotently() {
    let store = MemoryTaskStore::new();
    let (task, _) = store.insert(record()).await.expect("insert");
    store
        .link_message(&task.task_id, &ClientMsgId::from_string("msg_continue"))
        .await
        .expect("link");
    let linked = store
        .get_by_message(&ClientMsgId::from_string("msg_continue"))
        .await
        .expect("lookup")
        .expect("linked");
    assert_eq!(linked.task_id, task.task_id);

    store
        .link_message(&task.task_id, &ClientMsgId::from_string("msg_continue"))
        .await
        .expect("idempotent link");
    let err = store
        .link_message(
            &TurnId::from_string("turn_missing"),
            &ClientMsgId::from_string("msg_continue"),
        )
        .await
        .expect_err("missing task");
    assert!(matches!(err, TaskStoreError::NotFound(_)));
}

#[tokio::test]
async fn file_store_links_continuation_messages_across_restart() {
    let dir = tempfile::tempdir().expect("tempdir");
    {
        let store = FileTaskStore::new(dir.path());
        let (task, _) = store.insert(record()).await.expect("insert");
        store
            .link_message(
                &task.task_id,
                &ClientMsgId::from_string("msg_continue_file"),
            )
            .await
            .expect("link");
    }
    let reopened = FileTaskStore::new(dir.path());
    let linked = reopened
        .get_by_message(&ClientMsgId::from_string("msg_continue_file"))
        .await
        .expect("lookup")
        .expect("linked");
    assert_eq!(linked.task_id.as_str(), "turn_1");
}

#[tokio::test]
async fn unsafe_task_id_is_rejected() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = FileTaskStore::new(dir.path());
    let err = store
        .get(&TurnId::from_string("../evil"))
        .await
        .expect_err("escape");
    assert!(matches!(err, TaskStoreError::UnsafeTaskId(_)));
}

#[tokio::test]
async fn update_missing_task_is_an_error() {
    let store = MemoryTaskStore::new();
    let err = store
        .update_state(&TurnId::from_string("turn_missing"), TaskState::Working, 1)
        .await
        .expect_err("missing");
    assert!(matches!(err, TaskStoreError::NotFound(_)));
}

#[test]
fn message_id_hex_is_stable() {
    assert_eq!(hex(b"m1"), "6d31");
}
