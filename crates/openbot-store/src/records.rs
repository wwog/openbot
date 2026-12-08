//! Session 目录记录：重启后据此重建目录，不存事件。
//! 负责幂等写入与读取；不负责 session 生命周期决策（Supervisor 负责）。
//! 文件实现用 tmp + rename，避免半写记录被当成有效目录。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use openbot_core::{SessionId, SessionRecord, SessionStatus};
use tokio::sync::{Mutex, RwLock};

/// 目录记录错误。
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum RecordError {
    #[error("io error: {0}")]
    Io(String),
    #[error("invalid session record: {0}")]
    Invalid(String),
    #[error("session id {0:?} is not a safe path component")]
    UnsafeSessionId(String),
    #[error("sqlite error: {0}")]
    Db(String),
}

impl From<std::io::Error> for RecordError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error.to_string())
    }
}

impl From<rusqlite::Error> for RecordError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Db(error.to_string())
    }
}

/// Session 目录端口。
#[async_trait]
pub trait SessionRecordStore: Send + Sync {
    async fn put(&self, record: &SessionRecord) -> Result<(), RecordError>;
    async fn get(&self, session: &SessionId) -> Result<Option<SessionRecord>, RecordError>;
    async fn list(&self) -> Result<Vec<SessionRecord>, RecordError>;
    async fn update_status(
        &self,
        session: &SessionId,
        status: SessionStatus,
    ) -> Result<(), RecordError>;
}

/// 进程内目录；测试和嵌入式默认。
#[derive(Debug, Default)]
pub struct MemorySessionRecordStore {
    records: RwLock<HashMap<SessionId, SessionRecord>>,
}

impl MemorySessionRecordStore {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait]
impl SessionRecordStore for MemorySessionRecordStore {
    async fn put(&self, record: &SessionRecord) -> Result<(), RecordError> {
        self.records
            .write()
            .await
            .insert(record.id.clone(), record.clone());
        Ok(())
    }

    async fn get(&self, session: &SessionId) -> Result<Option<SessionRecord>, RecordError> {
        Ok(self.records.read().await.get(session).cloned())
    }

    async fn list(&self) -> Result<Vec<SessionRecord>, RecordError> {
        let mut records = self
            .records
            .read()
            .await
            .values()
            .cloned()
            .collect::<Vec<_>>();
        records.sort_by(|a, b| {
            a.created_at_ms
                .cmp(&b.created_at_ms)
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(records)
    }

    async fn update_status(
        &self,
        session: &SessionId,
        status: SessionStatus,
    ) -> Result<(), RecordError> {
        let mut records = self.records.write().await;
        let record = records
            .get_mut(session)
            .ok_or_else(|| RecordError::Invalid(format!("unknown session {session}")))?;
        record.status = status;
        Ok(())
    }
}

/// 文件目录：每 session 一个 `record.json`。
#[derive(Debug)]
pub struct FileSessionRecordStore {
    root: PathBuf,
    write_lock: Mutex<()>,
}

impl FileSessionRecordStore {
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            write_lock: Mutex::new(()),
        }
    }

    fn path_for(&self, session: &SessionId) -> Result<PathBuf, RecordError> {
        let id = session.as_str();
        let safe = !id.is_empty()
            && id
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-');
        if !safe {
            return Err(RecordError::UnsafeSessionId(id.to_owned()));
        }
        Ok(self.root.join("sessions").join(id).join("record.json"))
    }
}

#[async_trait]
impl SessionRecordStore for FileSessionRecordStore {
    async fn put(&self, record: &SessionRecord) -> Result<(), RecordError> {
        let _guard = self.write_lock.lock().await;
        let path = self.path_for(&record.id)?;
        let dir = path
            .parent()
            .ok_or_else(|| RecordError::Invalid("no parent".into()))?;
        tokio::fs::create_dir_all(dir).await?;
        let bytes = serde_json::to_vec_pretty(record)
            .map_err(|error| RecordError::Invalid(error.to_string()))?;
        let tmp = path.with_extension("json.tmp");
        tokio::fs::write(&tmp, bytes).await?;
        tokio::fs::rename(&tmp, &path).await?;
        Ok(())
    }

    async fn get(&self, session: &SessionId) -> Result<Option<SessionRecord>, RecordError> {
        let path = self.path_for(session)?;
        let bytes = match tokio::fs::read(&path).await {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let record: SessionRecord = serde_json::from_slice(&bytes)
            .map_err(|error| RecordError::Invalid(error.to_string()))?;
        if record.id != *session {
            return Err(RecordError::Invalid(format!(
                "record id {} does not match directory {session}",
                record.id
            )));
        }
        Ok(Some(record))
    }

    async fn list(&self) -> Result<Vec<SessionRecord>, RecordError> {
        let sessions_dir = self.root.join("sessions");
        let mut entries = match tokio::fs::read_dir(&sessions_dir).await {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error.into()),
        };
        let mut records = Vec::new();
        while let Some(entry) = entries.next_entry().await? {
            if !entry.file_type().await?.is_dir() {
                continue;
            }
            let path = entry.path().join("record.json");
            let bytes = match tokio::fs::read(&path).await {
                Ok(bytes) => bytes,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error.into()),
            };
            let record: SessionRecord = serde_json::from_slice(&bytes)
                .map_err(|error| RecordError::Invalid(error.to_string()))?;
            records.push(record);
        }
        records.sort_by(|a, b| {
            a.created_at_ms
                .cmp(&b.created_at_ms)
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(records)
    }

    async fn update_status(
        &self,
        session: &SessionId,
        status: SessionStatus,
    ) -> Result<(), RecordError> {
        let mut record = self
            .get(session)
            .await?
            .ok_or_else(|| RecordError::Invalid(format!("unknown session {session}")))?;
        record.status = status;
        self.put(&record).await
    }
}

/// 目录实现选择：内存用于测试，文件用于生产。
#[must_use]
pub fn file_record_path(root: &Path, session: &SessionId) -> PathBuf {
    root.join("sessions")
        .join(session.as_str())
        .join("record.json")
}

/// 共享所有权别名，便于 Supervisor 持有 trait object。
pub type SharedRecordStore = Arc<dyn SessionRecordStore>;

#[cfg(test)]
#[path = "records_test.rs"]
mod tests;
