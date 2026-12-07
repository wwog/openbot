use super::*;
use openbot_core::AgentId;

fn conversation() -> MemoryScope {
    MemoryScope::Conversation {
        conversation: ConversationId::from_string("conv_1"),
    }
}

fn draft(text: &str, at_ms: u64) -> MemoryDraft {
    MemoryDraft {
        scope: conversation(),
        text: text.to_owned(),
        provenance: MemoryProvenance::new("test"),
        created_at_ms: at_ms,
        tags: vec!["pref".to_owned()],
    }
}

#[tokio::test]
async fn write_recall_and_scope_isolation() {
    let store = MemoryStoreMemory::new();
    let fact = store
        .write(draft("用户偏好中文回答", 10))
        .await
        .expect("write");
    assert_eq!(fact.provenance.source, "test");
    assert_eq!(fact.text, "用户偏好中文回答");

    let recalled = store
        .recall(&conversation(), "偏好", 5)
        .await
        .expect("recall");
    assert_eq!(recalled, vec![fact.clone()]);
    assert!(
        store
            .recall(&MemoryScope::Global, "偏好", 5)
            .await
            .expect("global")
            .is_empty()
    );
    let other = MemoryScope::Agent {
        agent: AgentRef::new(AgentId::from_string("coder"), 1),
    };
    assert!(store.recall(&other, "", 5).await.expect("agent").is_empty());
}

#[tokio::test]
async fn recall_ranks_matches_then_recency() {
    let store = MemoryStoreMemory::new();
    store
        .write(draft("用户喜欢 Rust", 10))
        .await
        .expect("first");
    store
        .write(draft("用户喜欢 Rust 和中文回答", 20))
        .await
        .expect("second");
    store
        .write(draft("部署环境是 macOS", 30))
        .await
        .expect("third");
    let recalled = store
        .recall(&conversation(), "Rust", 5)
        .await
        .expect("recall");
    assert_eq!(recalled.len(), 2);
    assert!(recalled[0].text.contains("中文回答"), "more matches first");
    assert!(recalled[1].text.contains("Rust"));
}

#[tokio::test]
async fn empty_query_returns_recent_and_limit_is_applied() {
    let store = MemoryStoreMemory::new();
    for index in 0..5 {
        store
            .write(draft(&format!("fact {index}"), index))
            .await
            .expect("write");
    }
    let recalled = store.recall(&conversation(), "", 2).await.expect("recall");
    assert_eq!(recalled.len(), 2);
    assert_eq!(recalled[0].text, "fact 4");
}

#[tokio::test]
async fn invalid_text_is_rejected() {
    let store = MemoryStoreMemory::new();
    let err = store.write(draft("   ", 1)).await.expect_err("empty");
    assert!(matches!(err, MemoryError::InvalidText { .. }));
    let long = "x".repeat(MAX_TEXT_CHARS + 1);
    let err = store.write(draft(&long, 1)).await.expect_err("long");
    assert!(matches!(err, MemoryError::InvalidText { .. }));
}

#[tokio::test]
async fn file_store_survives_reopen_and_partial_tail() {
    let dir = tempfile::tempdir().expect("tempdir");
    {
        let store = FileMemoryStore::new(dir.path());
        store.write(draft("用户偏好中文", 10)).await.expect("write");
    }
    let path = dir.path().join("memory").join("facts.jsonl");
    use std::io::Write as _;
    let mut raw = std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .expect("open raw");
    raw.write_all(b"{\"id\":\"mem_partial\"").expect("partial");
    raw.flush().expect("flush");

    let reopened = FileMemoryStore::new(dir.path());
    let recalled = reopened
        .recall(&conversation(), "中文", 5)
        .await
        .expect("recall");
    assert_eq!(recalled.len(), 1);
    reopened
        .write(draft("第二条", 20))
        .await
        .expect("append after partial");
    assert_eq!(
        reopened
            .list(&conversation(), 10)
            .await
            .expect("list")
            .len(),
        2
    );
}

#[tokio::test]
async fn provenance_keeps_message_and_model_refs() {
    let store = MemoryStoreMemory::new();
    let mut provenance = MemoryProvenance::new("bot_decision");
    provenance.conversation = Some(ConversationId::from_string("conv_1"));
    provenance.message_id = Some(ClientMsgId::from_string("cmsg_1"));
    provenance.bot_id = Some(BotId::from_string("router"));
    provenance.model = Some("deepseek-chat".to_owned());
    let fact = store
        .write(MemoryDraft {
            scope: conversation(),
            text: "记住这个".to_owned(),
            provenance: provenance.clone(),
            created_at_ms: 1,
            tags: Vec::new(),
        })
        .await
        .expect("write");
    assert_eq!(fact.provenance, provenance);
}
