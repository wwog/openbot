use super::*;
use openbot_core::{
    AgentId, AgentRef, BotId, BotLevel, BotProfile, BotScope, BotVisibility, DiscoveryCard,
    SessionTemplate,
};
use std::path::PathBuf;

use crate::sqlite::SqliteStore;

fn profile(id: &str, version: u32, level: u32) -> BotProfile {
    BotProfile::new(
        BotId::from_string(id),
        version,
        format!("{id} v{version}"),
        "You are a careful assistant.",
        DiscoveryCard::new(format!("{id} discovery")).expect("card"),
        BotLevel::new(level),
        BotVisibility::Public,
        BotScope::default_scope(),
        AgentRef::new(AgentId::from_string("coder"), 1),
        SessionTemplate::new(PathBuf::from("/tmp/ws")),
    )
}

fn filter() -> BotListFilter {
    BotListFilter::default()
}

#[tokio::test]
async fn memory_register_get_list_and_version_latest() {
    let registry = InMemoryBotRegistry::new();
    registry
        .register(profile("a", 1, 0))
        .await
        .expect("register a1");
    registry
        .register(profile("a", 2, 1))
        .await
        .expect("register a2");
    registry
        .register(profile("b", 1, 2))
        .await
        .expect("register b1");

    let latest = registry
        .get(&BotId::from_string("a"))
        .await
        .expect("get")
        .expect("present");
    assert_eq!(latest.profile.version, 2);

    let all = registry.list(&filter()).await.expect("list");
    assert_eq!(all.len(), 2);
    assert!(all.iter().any(|record| record.profile.id.as_str() == "a"));
    assert!(all.iter().any(|record| record.profile.id.as_str() == "b"));

    let all_versions = registry
        .list(&BotListFilter {
            include_all_versions: true,
            ..filter()
        })
        .await
        .expect("list all");
    assert_eq!(all_versions.len(), 3);
}

#[tokio::test]
async fn memory_register_is_idempotent_and_conflicts_on_changed_content() {
    let registry = InMemoryBotRegistry::new();
    let first = profile("a", 1, 0);
    registry.register(first.clone()).await.expect("first");
    registry.register(first.clone()).await.expect("idempotent");

    let mut changed = first;
    changed.soul.push_str(" Be concise.");
    let error = registry.register(changed).await.expect_err("conflict");
    assert!(matches!(error, BotRegistryError::VersionConflict { .. }));
}

#[tokio::test]
async fn memory_list_filters_by_scope_visibility_and_level() {
    let registry = InMemoryBotRegistry::new();
    let mut public = profile("public", 1, 3);
    public.visibility = BotVisibility::Public;
    let mut scoped = profile("scoped", 1, 1);
    scoped.visibility = BotVisibility::Scope;
    scoped.scope = BotScope::new("team").expect("scope");
    registry.register(public).await.expect("public");
    registry.register(scoped).await.expect("scoped");

    let only_public = registry
        .list(&BotListFilter {
            visibilities: vec![BotVisibility::Public],
            ..filter()
        })
        .await
        .expect("list");
    assert_eq!(only_public.len(), 1);
    assert_eq!(only_public[0].profile.id.as_str(), "public");

    let team = registry
        .list(&BotListFilter {
            scope: Some(BotScope::new("team").expect("scope")),
            ..filter()
        })
        .await
        .expect("list");
    assert_eq!(team.len(), 1);
    assert_eq!(team[0].profile.id.as_str(), "scoped");

    let low = registry
        .list(&BotListFilter {
            max_level: Some(BotLevel::new(1)),
            ..filter()
        })
        .await
        .expect("list");
    assert_eq!(low.len(), 1);
    assert_eq!(low[0].profile.id.as_str(), "scoped");
}

#[tokio::test]
async fn sqlite_registry_roundtrip_and_reopen() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("openbot.db");
    let store = SqliteStore::open(&path).expect("open");
    store.register(profile("a", 1, 0)).await.expect("register");
    store
        .register(profile("a", 2, 1))
        .await
        .expect("register v2");
    store
        .register(profile("b", 1, 2))
        .await
        .expect("register b");

    let latest = store
        .get(&BotId::from_string("a"))
        .await
        .expect("get")
        .expect("present");
    assert_eq!(latest.profile.version, 2);

    let listed = store.list(&filter()).await.expect("list");
    assert_eq!(listed.len(), 2);

    drop(store);
    let reopened = SqliteStore::open(&path).expect("reopen");
    let again = reopened
        .get(&BotId::from_string("a"))
        .await
        .expect("get")
        .expect("present");
    assert_eq!(again.profile.version, 2);
    assert_eq!(
        again.profile.compute_content_hash(),
        latest.profile.compute_content_hash()
    );
}

#[tokio::test]
async fn sqlite_registry_conflict_is_detected() {
    let store = SqliteStore::open_in_memory().expect("open");
    let first = profile("a", 1, 0);
    store.register(first.clone()).await.expect("first");
    store.register(first.clone()).await.expect("idempotent");

    let mut changed = first;
    changed.soul.push_str(" Be concise.");
    let error = store.register(changed).await.expect_err("conflict");
    assert!(matches!(error, BotRegistryError::VersionConflict { .. }));
}

#[tokio::test]
async fn sqlite_registry_delete_removes_all_versions() {
    let store = SqliteStore::open_in_memory().expect("open");
    store.register(profile("a", 1, 0)).await.expect("a1");
    store.register(profile("a", 2, 1)).await.expect("a2");
    assert!(
        store
            .delete(&BotId::from_string("a"))
            .await
            .expect("delete")
    );
    assert!(
        store
            .get(&BotId::from_string("a"))
            .await
            .expect("get")
            .is_none()
    );
    assert!(
        !store
            .delete(&BotId::from_string("a"))
            .await
            .expect("delete again")
    );
}

#[tokio::test]
async fn v1_database_migrates_to_v2_and_accepts_bots() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("openbot.db");
    {
        let conn = rusqlite::Connection::open(&path).expect("raw open");
        conn.execute_batch(
            "CREATE TABLE projects (
                 id TEXT PRIMARY KEY,
                 name TEXT NOT NULL UNIQUE,
                 root_path TEXT NOT NULL,
                 created_at_ms INTEGER NOT NULL,
                 updated_at_ms INTEGER NOT NULL
             );
             CREATE TABLE sessions (
                 id TEXT PRIMARY KEY,
                 name TEXT,
                 project_id TEXT REFERENCES projects(id) ON DELETE SET NULL,
                 status TEXT NOT NULL,
                 spec_json TEXT NOT NULL,
                 created_at_ms INTEGER NOT NULL,
                 updated_at_ms INTEGER NOT NULL
             );
             PRAGMA user_version = 1;",
        )
        .expect("v1 schema");
    }

    let store = SqliteStore::open(&path).expect("migrate");
    store
        .register(profile("migrated", 1, 0))
        .await
        .expect("register after migration");

    let conn = rusqlite::Connection::open(&path).expect("raw reopen");
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .expect("version");
    assert_eq!(version, 3);
    let bots: i64 = conn
        .query_row("SELECT COUNT(*) FROM bots", [], |row| row.get(0))
        .expect("count");
    assert_eq!(bots, 1);
}
