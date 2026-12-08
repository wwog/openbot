//! SQLite 目录测试：迁移、会话名称/项目、状态更新、重启持久化、并发写。

use openbot_core::{
    AgentId, AgentRef, ProjectId, ProjectRecord, SessionId, SessionRecord, SessionSpec,
    SessionStatus,
};

use super::*;

fn spec(name: Option<&str>, project: Option<&ProjectId>) -> SessionSpec {
    let mut spec = SessionSpec::new(
        AgentRef::new(AgentId::from_string("coder"), 1),
        PathBuf::from("/tmp/workspace"),
    );
    if let Some(name) = name {
        spec = spec.with_name(name);
    }
    if let Some(project) = project {
        spec = spec.with_project(project.clone());
    }
    spec
}

fn record(id: &str, name: Option<&str>, project: Option<&ProjectId>) -> SessionRecord {
    SessionRecord {
        id: SessionId::from_string(id),
        spec: spec(name, project),
        status: SessionStatus::Active,
        created_at_ms: 100,
    }
}

#[tokio::test]
async fn session_round_trip_preserves_name_and_project() {
    let store = SqliteStore::open_in_memory().unwrap();
    let project = ProjectId::generate();
    store
        .put_project(&ProjectRecord {
            id: project.clone(),
            name: "openbot".into(),
            root_path: PathBuf::from("/tmp/workspace"),
            memory_enabled: false,
            created_at_ms: 1,
            updated_at_ms: 1,
        })
        .await
        .unwrap();
    let record = record("sess-1", Some("Fix login"), Some(&project));
    store.put(&record).await.unwrap();
    let loaded = store.get(&record.id).await.unwrap().unwrap();
    assert_eq!(loaded.spec.name.as_deref(), Some("Fix login"));
    assert_eq!(loaded.spec.project_id.as_ref(), Some(&project));
    assert_eq!(loaded.status, SessionStatus::Active);
    assert_eq!(store.list().await.unwrap(), vec![record]);
}

#[tokio::test]
async fn project_memory_flag_round_trips() {
    let store = SqliteStore::open_in_memory().unwrap();
    let project = ProjectRecord {
        id: ProjectId::generate(),
        name: "memory".into(),
        root_path: PathBuf::from("/tmp/memory"),
        memory_enabled: true,
        created_at_ms: 1,
        updated_at_ms: 1,
    };
    store.put_project(&project).await.unwrap();
    let loaded = store.get_project(&project.id).await.unwrap().unwrap();
    assert!(loaded.memory_enabled);
    assert_eq!(loaded, project);
}

#[tokio::test]
async fn v2_database_migrates_projects_memory_column() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("openbot.db");
    {
        let conn = rusqlite::Connection::open(&path).expect("create v2 db");
        conn.execute_batch(
            "CREATE TABLE projects (
                 id TEXT PRIMARY KEY,
                 name TEXT NOT NULL UNIQUE,
                 root_path TEXT NOT NULL,
                 created_at_ms INTEGER NOT NULL,
                 updated_at_ms INTEGER NOT NULL
             );
             INSERT INTO projects (id, name, root_path, created_at_ms, updated_at_ms)
             VALUES ('proj_legacy', 'legacy', '/tmp/legacy', 1, 1);
             PRAGMA user_version = 2;",
        )
        .expect("seed v2 schema");
    }

    let store = SqliteStore::open(&path).expect("migrate v2 to v3");
    let project = store
        .get_project(&ProjectId::from_string("proj_legacy"))
        .await
        .expect("get")
        .expect("legacy project");
    assert!(!project.memory_enabled, "旧项目默认关闭记忆");

    let mut updated = project;
    updated.memory_enabled = true;
    updated.updated_at_ms = 2;
    store.put_project(&updated).await.expect("enable memory");
    let reloaded = store
        .get_project(&updated.id)
        .await
        .expect("get")
        .expect("project");
    assert!(reloaded.memory_enabled);

    let version: i64 = {
        let conn = rusqlite::Connection::open(&path).expect("reopen");
        conn.query_row("PRAGMA user_version", [], |row| row.get(0))
            .expect("version")
    };
    assert_eq!(version, SCHEMA_VERSION);
}

#[tokio::test]
async fn update_status_rejects_unknown_session() {
    let store = SqliteStore::open_in_memory().unwrap();
    let error = store
        .update_status(&SessionId::from_string("missing"), SessionStatus::Archived)
        .await
        .unwrap_err();
    assert!(matches!(error, RecordError::Invalid(_)));
}

#[tokio::test]
async fn projects_are_unique_by_name() {
    let store = SqliteStore::open_in_memory().unwrap();
    let first = ProjectRecord {
        id: ProjectId::generate(),
        name: "openbot".into(),
        root_path: PathBuf::from("/tmp/openbot"),
        memory_enabled: false,
        created_at_ms: 1,
        updated_at_ms: 1,
    };
    store.put_project(&first).await.unwrap();
    let mut second = first.clone();
    second.id = ProjectId::generate();
    // SQLite UNIQUE 约束应拒绝重名；调用方据此返回 409。
    let error = store.put_project(&second).await.unwrap_err();
    assert!(matches!(error, RecordError::Db(_)));
}

#[tokio::test]
async fn deleting_project_detaches_sessions() {
    let store = SqliteStore::open_in_memory().unwrap();
    let project = ProjectRecord {
        id: ProjectId::generate(),
        name: "p".into(),
        root_path: PathBuf::from("/tmp/p"),
        memory_enabled: false,
        created_at_ms: 1,
        updated_at_ms: 1,
    };
    store.put_project(&project).await.unwrap();
    store
        .put(&record("sess-1", None, Some(&project.id)))
        .await
        .unwrap();
    store.delete_project(&project.id).await.unwrap();
    // 外键 ON DELETE SET NULL 在 sessions.project_id 上生效。
    let conn = store.conn.lock().unwrap();
    let project_id: Option<String> = conn
        .query_row(
            "SELECT project_id FROM sessions WHERE id = 'sess-1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(project_id, None);
}

#[tokio::test]
async fn file_database_survives_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("openbot.db");
    {
        let store = SqliteStore::open(&path).unwrap();
        store
            .put(&record("sess-1", Some("persisted"), None))
            .await
            .unwrap();
    }
    let store = SqliteStore::open(&path).unwrap();
    let loaded = store
        .get(&SessionId::from_string("sess-1"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(loaded.spec.name.as_deref(), Some("persisted"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_puts_are_serialized() {
    let store = SqliteStore::open_in_memory().unwrap();
    let mut handles = Vec::new();
    for index in 0..16 {
        let store = store.clone();
        handles.push(tokio::spawn(async move {
            store
                .put(&record(&format!("sess-{index}"), Some("n"), None))
                .await
        }));
    }
    for handle in handles {
        handle.await.unwrap().unwrap();
    }
    assert_eq!(store.list().await.unwrap().len(), 16);
}
