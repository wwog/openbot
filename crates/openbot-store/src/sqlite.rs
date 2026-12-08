//! SQLite 目录：session 记录、名称、项目归属的唯一可查询索引。
//! 负责 schema 迁移、幂等写入、按项目/状态查询；不存事件正文（事件仍在 JSONL）。
//! 所有查询在 `spawn_blocking` 里执行，actor/async 线程不持锁做 IO。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use openbot_core::{
    ProjectId, ProjectRecord, SessionId, SessionRecord, SessionSpec, SessionStatus,
};
use rusqlite::{Connection, OptionalExtension, params};
use tokio::sync::RwLock;

use crate::records::{RecordError, SessionRecordStore};

const SCHEMA_VERSION: i64 = 3;

/// SQLite 存储；同一文件可被多个句柄打开（WAL）。
#[derive(Clone)]
pub struct SqliteStore {
    conn: Arc<Mutex<Connection>>,
    path: Option<PathBuf>,
}

impl std::fmt::Debug for SqliteStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SqliteStore")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

impl SqliteStore {
    /// 打开/创建数据库并执行迁移；父目录会自动创建。
    pub fn open(path: impl AsRef<Path>) -> Result<Self, RecordError> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(&path)?;
        migrate(&conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            path: Some(path),
        })
    }

    /// 测试用内存库；每个实例独立。
    pub fn open_in_memory() -> Result<Self, RecordError> {
        let conn = Connection::open_in_memory()?;
        migrate(&conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            path: None,
        })
    }

    /// 数据库路径；内存库返回 None。
    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub(crate) async fn call<T, F>(&self, operation: F) -> Result<T, RecordError>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> Result<T, RecordError> + Send + 'static,
    {
        let conn = self.conn.clone();
        tokio::task::spawn_blocking(move || {
            let conn = conn
                .lock()
                .map_err(|_| RecordError::Db("sqlite connection poisoned".into()))?;
            operation(&conn)
        })
        .await
        .map_err(|error| RecordError::Db(format!("sqlite task failed: {error}")))?
    }
}

fn migrate(conn: &Connection) -> Result<(), RecordError> {
    conn.execute_batch(
        "PRAGMA journal_mode=WAL;
         PRAGMA synchronous=NORMAL;
         PRAGMA foreign_keys=ON;
         PRAGMA busy_timeout=5000;",
    )?;
    let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if version > SCHEMA_VERSION {
        return Err(RecordError::Db(format!(
            "database schema version {version} is newer than supported {SCHEMA_VERSION}"
        )));
    }
    if version == 0 {
        conn.execute_batch(
            "BEGIN;
             CREATE TABLE IF NOT EXISTS projects (
                 id TEXT PRIMARY KEY,
                 name TEXT NOT NULL UNIQUE,
                 root_path TEXT NOT NULL,
                 created_at_ms INTEGER NOT NULL,
                 updated_at_ms INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS sessions (
                 id TEXT PRIMARY KEY,
                 name TEXT,
                 project_id TEXT REFERENCES projects(id) ON DELETE SET NULL,
                 status TEXT NOT NULL,
                 spec_json TEXT NOT NULL,
                 created_at_ms INTEGER NOT NULL,
                 updated_at_ms INTEGER NOT NULL
             );
             CREATE INDEX IF NOT EXISTS sessions_project_id ON sessions(project_id);
             CREATE INDEX IF NOT EXISTS sessions_updated_at ON sessions(updated_at_ms);
             PRAGMA user_version = 1;
             COMMIT;",
        )?;
    }
    if version < 2 {
        conn.execute_batch(
            "BEGIN;
             CREATE TABLE IF NOT EXISTS bots (
                 id TEXT NOT NULL,
                 version INTEGER NOT NULL,
                 name TEXT NOT NULL,
                 content_hash TEXT NOT NULL,
                 spec_json TEXT NOT NULL,
                 created_at_ms INTEGER NOT NULL,
                 updated_at_ms INTEGER NOT NULL,
                 PRIMARY KEY (id, version)
             );
             CREATE INDEX IF NOT EXISTS bots_updated_at ON bots(updated_at_ms);
             CREATE TABLE IF NOT EXISTS bot_threads (
                 id TEXT PRIMARY KEY,
                 participants_json TEXT NOT NULL,
                 scope TEXT NOT NULL,
                 status TEXT NOT NULL,
                 created_at_ms INTEGER NOT NULL,
                 updated_at_ms INTEGER NOT NULL,
                 last_seq INTEGER NOT NULL DEFAULT 0
             );
             CREATE INDEX IF NOT EXISTS bot_threads_updated_at ON bot_threads(updated_at_ms);
             PRAGMA user_version = 2;
             COMMIT;",
        )?;
    }
    if version < 3 {
        conn.execute_batch(
            "BEGIN;
             ALTER TABLE projects ADD COLUMN memory_enabled INTEGER NOT NULL DEFAULT 0;
             PRAGMA user_version = 3;
             COMMIT;",
        )?;
    }
    Ok(())
}

#[async_trait]
impl SessionRecordStore for SqliteStore {
    async fn put(&self, record: &SessionRecord) -> Result<(), RecordError> {
        let record = record.clone();
        self.call(move |conn| {
            let spec_json = serde_json::to_string(&record.spec)
                .map_err(|error| RecordError::Invalid(error.to_string()))?;
            let project_id = record.spec.project_id.as_ref().map(ToString::to_string);
            let now = now_ms();
            conn.execute(
                "INSERT INTO sessions (id, name, project_id, status, spec_json, created_at_ms, updated_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT(id) DO UPDATE SET
                     name = excluded.name,
                     project_id = excluded.project_id,
                     status = excluded.status,
                     spec_json = excluded.spec_json,
                     updated_at_ms = excluded.updated_at_ms",
                params![
                    record.id.as_str(),
                    record.spec.name,
                    project_id,
                    status_str(record.status),
                    spec_json,
                    i64::try_from(record.created_at_ms).unwrap_or(i64::MAX),
                    i64::try_from(now).unwrap_or(i64::MAX),
                ],
            )?;
            Ok(())
        })
        .await
    }

    async fn get(&self, session: &SessionId) -> Result<Option<SessionRecord>, RecordError> {
        let id = session.to_string();
        self.call(move |conn| {
            conn.query_row(
                "SELECT id, status, spec_json, created_at_ms FROM sessions WHERE id = ?1",
                params![id],
                row_to_record,
            )
            .optional()
            .map_err(RecordError::from)
        })
        .await
    }

    async fn list(&self) -> Result<Vec<SessionRecord>, RecordError> {
        self.call(|conn| {
            let mut statement = conn.prepare(
                "SELECT id, status, spec_json, created_at_ms FROM sessions
                 ORDER BY created_at_ms, id",
            )?;
            let rows = statement
                .query_map([], row_to_record)?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })
        .await
    }

    async fn update_status(
        &self,
        session: &SessionId,
        status: SessionStatus,
    ) -> Result<(), RecordError> {
        let id = session.to_string();
        self.call(move |conn| {
            let updated = conn.execute(
                "UPDATE sessions SET status = ?2, updated_at_ms = ?3 WHERE id = ?1",
                params![
                    id,
                    status_str(status),
                    i64::try_from(now_ms()).unwrap_or(i64::MAX)
                ],
            )?;
            if updated == 0 {
                return Err(RecordError::Invalid(format!("unknown session {id}")));
            }
            Ok(())
        })
        .await
    }
}

fn row_to_record(row: &rusqlite::Row<'_>) -> rusqlite::Result<SessionRecord> {
    let id: String = row.get(0)?;
    let status: String = row.get(1)?;
    let spec_json: String = row.get(2)?;
    let created_at_ms: i64 = row.get(3)?;
    Ok(SessionRecord {
        id: SessionId::from_string(id),
        status: parse_status(&status).unwrap_or(SessionStatus::Failed),
        spec: serde_json::from_str::<SessionSpec>(&spec_json).map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(
                2,
                rusqlite::types::Type::Text,
                Box::new(error),
            )
        })?,
        created_at_ms: u64::try_from(created_at_ms).unwrap_or(0),
    })
}

fn status_str(status: SessionStatus) -> &'static str {
    match status {
        SessionStatus::Creating => "creating",
        SessionStatus::Active => "active",
        SessionStatus::Idle => "idle",
        SessionStatus::Draining => "draining",
        SessionStatus::Archived => "archived",
        SessionStatus::Recovering => "recovering",
        SessionStatus::Failed => "failed",
    }
}

fn parse_status(value: &str) -> Option<SessionStatus> {
    match value {
        "creating" => Some(SessionStatus::Creating),
        "active" => Some(SessionStatus::Active),
        "idle" => Some(SessionStatus::Idle),
        "draining" => Some(SessionStatus::Draining),
        "archived" => Some(SessionStatus::Archived),
        "recovering" => Some(SessionStatus::Recovering),
        "failed" => Some(SessionStatus::Failed),
        _ => None,
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| u64::try_from(duration.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

/// 项目目录端口。
#[async_trait]
pub trait ProjectStore: Send + Sync {
    async fn put_project(&self, record: &ProjectRecord) -> Result<(), RecordError>;
    async fn get_project(&self, project: &ProjectId) -> Result<Option<ProjectRecord>, RecordError>;
    async fn list_projects(&self) -> Result<Vec<ProjectRecord>, RecordError>;
    async fn delete_project(&self, project: &ProjectId) -> Result<(), RecordError>;
}

#[async_trait]
impl ProjectStore for SqliteStore {
    async fn put_project(&self, record: &ProjectRecord) -> Result<(), RecordError> {
        let record = record.clone();
        self.call(move |conn| {
            conn.execute(
                "INSERT INTO projects (id, name, root_path, memory_enabled, created_at_ms, updated_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(id) DO UPDATE SET
                     name = excluded.name,
                     root_path = excluded.root_path,
                     memory_enabled = excluded.memory_enabled,
                     updated_at_ms = excluded.updated_at_ms",
                params![
                    record.id.as_str(),
                    record.name,
                    record.root_path.to_string_lossy(),
                    i64::from(record.memory_enabled),
                    i64::try_from(record.created_at_ms).unwrap_or(i64::MAX),
                    i64::try_from(record.updated_at_ms).unwrap_or(i64::MAX),
                ],
            )?;
            Ok(())
        })
        .await
    }

    async fn get_project(&self, project: &ProjectId) -> Result<Option<ProjectRecord>, RecordError> {
        let id = project.to_string();
        self.call(move |conn| {
            conn.query_row(
                "SELECT id, name, root_path, memory_enabled, created_at_ms, updated_at_ms
                 FROM projects WHERE id = ?1",
                params![id],
                row_to_project,
            )
            .optional()
            .map_err(RecordError::from)
        })
        .await
    }

    async fn list_projects(&self) -> Result<Vec<ProjectRecord>, RecordError> {
        self.call(|conn| {
            let mut statement = conn.prepare(
                "SELECT id, name, root_path, memory_enabled, created_at_ms, updated_at_ms
                 FROM projects ORDER BY created_at_ms, id",
            )?;
            let rows = statement
                .query_map([], row_to_project)?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })
        .await
    }

    async fn delete_project(&self, project: &ProjectId) -> Result<(), RecordError> {
        let id = project.to_string();
        self.call(move |conn| {
            conn.execute("DELETE FROM projects WHERE id = ?1", params![id])?;
            Ok(())
        })
        .await
    }
}

fn row_to_project(row: &rusqlite::Row<'_>) -> rusqlite::Result<ProjectRecord> {
    Ok(ProjectRecord {
        id: ProjectId::from_string(row.get::<_, String>(0)?),
        name: row.get(1)?,
        root_path: PathBuf::from(row.get::<_, String>(2)?),
        memory_enabled: row.get::<_, i64>(3)? != 0,
        created_at_ms: u64::try_from(row.get::<_, i64>(4)?).unwrap_or(0),
        updated_at_ms: u64::try_from(row.get::<_, i64>(5)?).unwrap_or(0),
    })
}

/// 进程内项目目录；测试/嵌入式默认。
#[derive(Debug, Default)]
pub struct MemoryProjectStore {
    projects: RwLock<HashMap<ProjectId, ProjectRecord>>,
}

impl MemoryProjectStore {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait]
impl ProjectStore for MemoryProjectStore {
    async fn put_project(&self, record: &ProjectRecord) -> Result<(), RecordError> {
        let mut projects = self.projects.write().await;
        if projects
            .values()
            .any(|existing| existing.name == record.name && existing.id != record.id)
        {
            return Err(RecordError::Invalid(format!(
                "project name `{}` already exists",
                record.name
            )));
        }
        projects.insert(record.id.clone(), record.clone());
        Ok(())
    }

    async fn get_project(&self, project: &ProjectId) -> Result<Option<ProjectRecord>, RecordError> {
        Ok(self.projects.read().await.get(project).cloned())
    }

    async fn list_projects(&self) -> Result<Vec<ProjectRecord>, RecordError> {
        let mut projects = self
            .projects
            .read()
            .await
            .values()
            .cloned()
            .collect::<Vec<_>>();
        projects.sort_by(|a, b| {
            a.created_at_ms
                .cmp(&b.created_at_ms)
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(projects)
    }

    async fn delete_project(&self, project: &ProjectId) -> Result<(), RecordError> {
        self.projects.write().await.remove(project);
        Ok(())
    }
}

#[cfg(test)]
#[path = "sqlite_test.rs"]
mod tests;
