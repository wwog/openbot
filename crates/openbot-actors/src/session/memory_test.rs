use super::*;
use openbot_core::{BotId, ProjectRecord};
use openbot_memory::{MemoryDraft, MemoryScope, MemoryStore, MemoryStoreMemory};
use openbot_store::MemoryProjectStore;
use std::path::PathBuf;

fn project(enabled: bool) -> ProjectRecord {
    ProjectRecord {
        id: ProjectId::from_string("proj_1"),
        name: "demo".to_owned(),
        root_path: PathBuf::from("/tmp/demo"),
        memory_enabled: enabled,
        created_at_ms: 1,
        updated_at_ms: 1,
    }
}

async fn seed_project_fact(store: &MemoryStoreMemory) {
    store
        .write(MemoryDraft {
            scope: MemoryScope::Project {
                project: ProjectId::from_string("proj_1"),
            },
            text: "项目使用 pnpm".to_owned(),
            provenance: MemoryProvenance::new("test"),
            created_at_ms: 1,
            tags: Vec::new(),
        })
        .await
        .expect("seed project");
}

#[tokio::test]
async fn project_memory_is_off_by_default() {
    let store = std::sync::Arc::new(MemoryStoreMemory::new());
    seed_project_fact(store.as_ref()).await;
    let projects = std::sync::Arc::new(MemoryProjectStore::new());
    projects.put_project(&project(false)).await.expect("put");
    let memory = SessionMemory::new(
        store,
        SessionOwner::User,
        Some(ProjectId::from_string("proj_1")),
        Some(projects),
        8,
    );
    assert!(memory.context("pnpm").await.is_none());
}

#[tokio::test]
async fn enabled_project_memory_is_injected() {
    let store = std::sync::Arc::new(MemoryStoreMemory::new());
    seed_project_fact(store.as_ref()).await;
    let projects = std::sync::Arc::new(MemoryProjectStore::new());
    projects.put_project(&project(true)).await.expect("put");
    let memory = SessionMemory::new(
        store,
        SessionOwner::User,
        Some(ProjectId::from_string("proj_1")),
        Some(projects),
        8,
    );
    let text = memory.context("pnpm").await.expect("memory context");
    assert!(text.contains("项目使用 pnpm"));
}

#[tokio::test]
async fn bot_owner_always_has_memory() {
    let store = std::sync::Arc::new(MemoryStoreMemory::new());
    store
        .write(MemoryDraft {
            scope: MemoryScope::Bot {
                bot: BotId::from_string("router"),
            },
            text: "Bot 偏好中文".to_owned(),
            provenance: MemoryProvenance::new("test"),
            created_at_ms: 1,
            tags: Vec::new(),
        })
        .await
        .expect("seed bot");
    let memory = SessionMemory::new(
        store,
        SessionOwner::Bot {
            bot_id: BotId::from_string("router"),
        },
        None,
        None,
        8,
    );
    let text = memory.context("中文").await.expect("bot memory");
    assert!(text.contains("Bot 偏好中文"));
}

#[tokio::test]
async fn completed_turn_writes_only_when_project_memory_enabled() {
    let store = std::sync::Arc::new(MemoryStoreMemory::new());
    let projects = std::sync::Arc::new(MemoryProjectStore::new());
    projects.put_project(&project(true)).await.expect("put");
    let memory = SessionMemory::new(
        store.clone(),
        SessionOwner::User,
        Some(ProjectId::from_string("proj_1")),
        Some(projects),
        8,
    );
    memory
        .remember_turn(
            &SessionId::from_string("sess_1"),
            &TurnId::from_string("turn_1"),
            "以后都用 pnpm 安装依赖",
            None,
            10,
        )
        .await;
    let facts = store
        .recall(
            &MemoryScope::Project {
                project: ProjectId::from_string("proj_1"),
            },
            "pnpm",
            8,
        )
        .await
        .expect("recall");
    assert_eq!(facts.len(), 1);
    assert!(facts[0].text.contains("pnpm"));
}
