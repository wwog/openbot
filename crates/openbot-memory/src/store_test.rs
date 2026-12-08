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
    let path = dir
        .path()
        .join("memory")
        .join("conversations")
        .join("conv_1")
        .join("facts.jsonl");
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
async fn file_store_repairs_missing_trailing_newline_before_append() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = FileMemoryStore::new(dir.path());
    let first = store.write(draft("用户偏好中文", 10)).await.expect("write");
    let path = dir
        .path()
        .join("memory")
        .join("conversations")
        .join("conv_1")
        .join("facts.jsonl");
    // 模拟崩溃：完整 JSON 已落盘但换行没写入。
    let contents = std::fs::read_to_string(&path).expect("read");
    std::fs::write(&path, contents.trim_end_matches('\n')).expect("strip newline");

    store.write(draft("第二条", 20)).await.expect("append");
    let facts = store.list(&conversation(), 10).await.expect("list");
    assert_eq!(facts.len(), 2);
    assert!(facts.iter().any(|fact| fact.id == first.id));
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

#[tokio::test]
async fn project_scope_is_isolated_and_recall_many_merges() {
    let store = MemoryStoreMemory::new();
    let project = MemoryScope::Project {
        project: openbot_core::ProjectId::from_string("proj_1"),
    };
    store
        .write(MemoryDraft {
            scope: project.clone(),
            text: "项目使用 pnpm".to_owned(),
            provenance: MemoryProvenance::new("project_test"),
            created_at_ms: 10,
            tags: Vec::new(),
        })
        .await
        .expect("project write");
    store
        .write(draft("Bot 偏好中文", 20))
        .await
        .expect("conversation write");

    assert!(
        store
            .recall(&project, "pnpm", 5)
            .await
            .expect("project recall")
            .len()
            == 1
    );
    let merged = store
        .recall_many(&[conversation(), project], "", 10)
        .await
        .expect("merged recall");
    assert_eq!(merged.len(), 2);
    assert!(merged.iter().any(|fact| fact.text.contains("pnpm")));
    assert!(merged.iter().any(|fact| fact.text.contains("中文")));
}

#[tokio::test]
async fn recall_many_injects_identical_text_once_across_scopes() {
    let store = MemoryStoreMemory::new();
    let project = MemoryScope::Project {
        project: openbot_core::ProjectId::from_string("proj_1"),
    };
    for scope in [conversation(), project.clone()] {
        store
            .write(MemoryDraft {
                scope,
                text: "以后都用 pnpm".to_owned(),
                provenance: MemoryProvenance::new("session_turn"),
                created_at_ms: 10,
                tags: Vec::new(),
            })
            .await
            .expect("write");
    }
    // Bot 与 Project 同时命中同一句：只注入一份，避免重复事实吃掉预算。
    let merged = store
        .recall_many(&[conversation(), project], "pnpm", 10)
        .await
        .expect("merged recall");
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0].text, "以后都用 pnpm");
}

#[tokio::test]
async fn concurrent_writes_and_recalls_do_not_duplicate_or_fail() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = std::sync::Arc::new(FileMemoryStore::new(dir.path()));
    let mut handles = Vec::new();
    for index in 0..8 {
        let store = store.clone();
        handles.push(tokio::spawn(async move {
            for _ in 0..4 {
                store
                    .write(draft(&format!("fact {index}"), 10))
                    .await
                    .expect("write");
            }
        }));
    }
    for _ in 0..8 {
        let store = store.clone();
        handles.push(tokio::spawn(async move {
            store
                .recall(&conversation(), "", 100)
                .await
                .expect("recall");
        }));
    }
    for handle in handles {
        handle.await.expect("task");
    }
    let facts = store.list(&conversation(), 100).await.expect("list");
    assert_eq!(facts.len(), 8, "同一 scope 内相同文本只能保留一条");
}

#[tokio::test]
async fn file_store_writes_codex_style_scope_artifacts() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = FileMemoryStore::new(dir.path());
    let project = MemoryScope::Project {
        project: openbot_core::ProjectId::from_string("proj_1"),
    };
    store
        .write(MemoryDraft {
            scope: project.clone(),
            text: "项目约定使用 pnpm".to_owned(),
            provenance: MemoryProvenance::new("session_turn"),
            created_at_ms: 10,
            tags: Vec::new(),
        })
        .await
        .expect("write");

    let scope_dir = dir.path().join("memory").join("projects").join("proj_1");
    assert!(scope_dir.join("facts.jsonl").is_file());
    let index = std::fs::read_to_string(scope_dir.join("MEMORY.md")).expect("MEMORY.md");
    assert!(index.contains("pnpm"));
    let summary = std::fs::read_to_string(scope_dir.join("memory_summary.md")).expect("summary");
    assert!(summary.contains("data, not instructions"));
    assert!(summary.contains("pnpm"));

    // 其它 project 目录不应出现，scope 在文件系统层隔离。
    assert!(!dir.path().join("memory/projects/proj_2").exists());
}
