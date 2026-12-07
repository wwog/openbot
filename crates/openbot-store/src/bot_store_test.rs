use super::*;

fn conversation() -> ConversationId {
    ConversationId::from_string("conv_1")
}

#[tokio::test]
async fn memory_conversation_seq_is_monotonic_and_recent_is_bounded() {
    let store = MemoryConversationStore::new();
    for index in 0..5 {
        let message = store
            .append(
                &conversation(),
                ConversationRole::User,
                &format!("m{index}"),
                1_000 + index,
            )
            .await
            .expect("append");
        assert_eq!(message.seq, index + 1);
    }
    let recent = store.recent(&conversation(), 2).await.expect("recent");
    assert_eq!(
        recent
            .iter()
            .map(|message| message.text.as_str())
            .collect::<Vec<_>>(),
        vec!["m3", "m4"]
    );
    assert!(
        store
            .recent(&ConversationId::from_string("conv_other"), 10)
            .await
            .expect("other")
            .is_empty()
    );
}

#[tokio::test]
async fn file_conversation_survives_reopen_and_partial_tail() {
    let dir = tempfile::tempdir().expect("tempdir");
    {
        let store = FileConversationStore::new(dir.path());
        store
            .append(&conversation(), ConversationRole::User, "first", 1)
            .await
            .expect("first");
        store
            .append(&conversation(), ConversationRole::Bot, "reply", 2)
            .await
            .expect("bot");
    }
    let path = dir
        .path()
        .join("bots")
        .join("conversations")
        .join("conv_1")
        .join("messages.jsonl");
    let mut raw = std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .expect("open raw");
    use std::io::Write as _;
    raw.write_all(b"{\"seq\":3,\"conversation\":\"conv_1\"")
        .expect("partial");
    raw.flush().expect("flush");

    let reopened = FileConversationStore::new(dir.path());
    let recent = reopened.recent(&conversation(), 10).await.expect("recent");
    assert_eq!(recent.len(), 2);
    let next = reopened
        .append(&conversation(), ConversationRole::User, "third", 3)
        .await
        .expect("append after partial");
    assert_eq!(next.seq, 3);
    assert_eq!(
        reopened
            .recent(&conversation(), 10)
            .await
            .expect("recent")
            .len(),
        3
    );
}

#[tokio::test]
async fn memory_binding_roundtrips_and_removes() {
    let store = MemoryBindingStore::new();
    let binding = Binding {
        conversation: conversation(),
        session_id: SessionId::from_string("sess_1"),
        updated_at_ms: 10,
        expires_at_ms: 20,
    };
    store.put(&binding).await.expect("put");
    assert_eq!(
        store.get(&conversation()).await.expect("get"),
        Some(binding.clone())
    );
    store.remove(&conversation()).await.expect("remove");
    assert!(store.get(&conversation()).await.expect("get").is_none());
}

#[tokio::test]
async fn file_binding_survives_reopen() {
    let dir = tempfile::tempdir().expect("tempdir");
    let binding = Binding {
        conversation: conversation(),
        session_id: SessionId::from_string("sess_1"),
        updated_at_ms: 10,
        expires_at_ms: 20,
    };
    {
        let store = FileBindingStore::new(dir.path());
        store.put(&binding).await.expect("put");
    }
    let reopened = FileBindingStore::new(dir.path());
    assert_eq!(
        reopened.get(&conversation()).await.expect("get"),
        Some(binding)
    );
    reopened.remove(&conversation()).await.expect("remove");
    assert!(reopened.get(&conversation()).await.expect("get").is_none());
}

#[tokio::test]
async fn unsafe_conversation_id_is_rejected() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = FileConversationStore::new(dir.path());
    let unsafe_id = ConversationId::from_string("../evil");
    let err = store
        .append(&unsafe_id, ConversationRole::User, "x", 1)
        .await
        .expect_err("escape");
    assert!(matches!(err, BotStoreError::UnsafeConversationId(_)));

    let bindings = FileBindingStore::new(dir.path());
    let err = bindings.get(&unsafe_id).await.expect_err("escape binding");
    assert!(matches!(err, BotStoreError::UnsafeConversationId(_)));
}
