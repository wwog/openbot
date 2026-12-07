//! TaskStore：taskId↔turnId、contextId↔sessionId、messageId 幂等索引。
//! 负责持久化映射与最近状态缓存；真实状态仍从 SessionLog 投影。
//! 不负责 enqueue/cancel，也不执行模型/工具。

use std::collections::HashMap;
use std::path::PathBuf;

use async_trait::async_trait;
use openbot_core::{ClientMsgId, SessionId, TurnId};
use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex, RwLock};

use crate::task::TaskState;

/// 任务映射记录；taskId 是 TurnId。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskRecord {
    pub task_id: TurnId,
    pub context_id: SessionId,
    pub message_id: ClientMsgId,
    pub created_at_ms: u64,
    pub input_text: String,
    pub last_state: TaskState,
    pub updated_at_ms: u64,
}

/// TaskStore 错误。
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum TaskStoreError {
    #[error("io error: {0}")]
    Io(String),
    #[error("invalid task record: {0}")]
    Invalid(String),
    #[error("task id {0:?} is not a safe path component")]
    UnsafeTaskId(String),
    #[error("task {0} does not exist")]
    NotFound(TurnId),
}

impl From<std::io::Error> for TaskStoreError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error.to_string())
    }
}

/// 任务索引端口。`insert` 必须原子地处理 messageId 幂等。
#[async_trait]
pub trait TaskStore: Send + Sync {
    /// 插入或返回已有记录；bool 表示是否新插入。
    async fn insert(&self, record: TaskRecord) -> Result<(TaskRecord, bool), TaskStoreError>;
    async fn get(&self, task_id: &TurnId) -> Result<Option<TaskRecord>, TaskStoreError>;
    async fn get_by_message(
        &self,
        message_id: &ClientMsgId,
    ) -> Result<Option<TaskRecord>, TaskStoreError>;
    async fn update_state(
        &self,
        task_id: &TurnId,
        state: TaskState,
        updated_at_ms: u64,
    ) -> Result<(), TaskStoreError>;
    /// 把续接消息 messageId 关联到已有 task；重复调用幂等。
    async fn link_message(
        &self,
        task_id: &TurnId,
        message_id: &ClientMsgId,
    ) -> Result<(), TaskStoreError>;
}

/// 进程内实现；单锁保证 messageId 幂等与 task 写入原子。
#[derive(Debug, Default)]
pub struct MemoryTaskStore {
    state: RwLock<MemoryState>,
}

#[derive(Debug, Default)]
struct MemoryState {
    tasks: HashMap<TurnId, TaskRecord>,
    messages: HashMap<ClientMsgId, TurnId>,
}

impl MemoryTaskStore {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait]
impl TaskStore for MemoryTaskStore {
    async fn insert(&self, record: TaskRecord) -> Result<(TaskRecord, bool), TaskStoreError> {
        let mut state = self.state.write().await;
        if let Some(task_id) = state.messages.get(&record.message_id)
            && let Some(existing) = state.tasks.get(task_id)
        {
            return Ok((existing.clone(), false));
        }
        if let Some(existing) = state.tasks.get(&record.task_id) {
            return Ok((existing.clone(), false));
        }
        state
            .messages
            .insert(record.message_id.clone(), record.task_id.clone());
        state.tasks.insert(record.task_id.clone(), record.clone());
        Ok((record, true))
    }

    async fn get(&self, task_id: &TurnId) -> Result<Option<TaskRecord>, TaskStoreError> {
        Ok(self.state.read().await.tasks.get(task_id).cloned())
    }

    async fn get_by_message(
        &self,
        message_id: &ClientMsgId,
    ) -> Result<Option<TaskRecord>, TaskStoreError> {
        let state = self.state.read().await;
        let Some(task_id) = state.messages.get(message_id) else {
            return Ok(None);
        };
        Ok(state.tasks.get(task_id).cloned())
    }

    async fn update_state(
        &self,
        task_id: &TurnId,
        state: TaskState,
        updated_at_ms: u64,
    ) -> Result<(), TaskStoreError> {
        let mut guard = self.state.write().await;
        let record = guard
            .tasks
            .get_mut(task_id)
            .ok_or_else(|| TaskStoreError::NotFound(task_id.clone()))?;
        record.last_state = state;
        record.updated_at_ms = updated_at_ms;
        Ok(())
    }

    async fn link_message(
        &self,
        task_id: &TurnId,
        message_id: &ClientMsgId,
    ) -> Result<(), TaskStoreError> {
        let mut state = self.state.write().await;
        if !state.tasks.contains_key(task_id) {
            return Err(TaskStoreError::NotFound(task_id.clone()));
        }
        state
            .messages
            .entry(message_id.clone())
            .or_insert_with(|| task_id.clone());
        Ok(())
    }
}

/// 文件实现：tasks/{task}.json + messages/{hex(messageId)}。
#[derive(Debug)]
pub struct FileTaskStore {
    root: PathBuf,
    write_lock: Mutex<()>,
}

impl FileTaskStore {
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            write_lock: Mutex::new(()),
        }
    }

    fn task_path(&self, task_id: &TurnId) -> Result<PathBuf, TaskStoreError> {
        let id = task_id.as_str();
        let safe = !id.is_empty()
            && id
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-');
        if !safe {
            return Err(TaskStoreError::UnsafeTaskId(id.to_owned()));
        }
        Ok(self
            .root
            .join("a2a")
            .join("tasks")
            .join(format!("{id}.json")))
    }

    fn message_path(&self, message_id: &ClientMsgId) -> PathBuf {
        self.root
            .join("a2a")
            .join("messages")
            .join(format!("{}.txt", hex(message_id.as_str().as_bytes())))
    }

    async fn read_task(&self, task_id: &TurnId) -> Result<Option<TaskRecord>, TaskStoreError> {
        let path = self.task_path(task_id)?;
        let bytes = match tokio::fs::read(&path).await {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let record: TaskRecord = serde_json::from_slice(&bytes)
            .map_err(|error| TaskStoreError::Invalid(error.to_string()))?;
        Ok(Some(record))
    }

    async fn write_task(&self, record: &TaskRecord) -> Result<(), TaskStoreError> {
        let path = self.task_path(&record.task_id)?;
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        let bytes = serde_json::to_vec_pretty(record)
            .map_err(|error| TaskStoreError::Invalid(error.to_string()))?;
        let tmp = path.with_extension("json.tmp");
        tokio::fs::write(&tmp, bytes).await?;
        tokio::fs::rename(&tmp, &path).await?;
        Ok(())
    }
}

#[async_trait]
impl TaskStore for FileTaskStore {
    async fn insert(&self, record: TaskRecord) -> Result<(TaskRecord, bool), TaskStoreError> {
        let _guard = self.write_lock.lock().await;
        let message_path = self.message_path(&record.message_id);
        if let Ok(bytes) = tokio::fs::read(&message_path).await {
            let task_id = String::from_utf8(bytes)
                .map_err(|error| TaskStoreError::Invalid(error.to_string()))?;
            let task_id = TurnId::from_string(task_id.trim());
            if let Some(existing) = self.read_task(&task_id).await? {
                return Ok((existing, false));
            }
        }
        if let Some(existing) = self.read_task(&record.task_id).await? {
            return Ok((existing, false));
        }
        self.write_task(&record).await?;
        if let Some(parent) = message_path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        let tmp = message_path.with_extension("txt.tmp");
        tokio::fs::write(&tmp, record.task_id.as_str()).await?;
        tokio::fs::rename(&tmp, &message_path).await?;
        Ok((record, true))
    }

    async fn get(&self, task_id: &TurnId) -> Result<Option<TaskRecord>, TaskStoreError> {
        self.read_task(task_id).await
    }

    async fn get_by_message(
        &self,
        message_id: &ClientMsgId,
    ) -> Result<Option<TaskRecord>, TaskStoreError> {
        let path = self.message_path(message_id);
        let bytes = match tokio::fs::read(&path).await {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let task_id =
            String::from_utf8(bytes).map_err(|error| TaskStoreError::Invalid(error.to_string()))?;
        self.get(&TurnId::from_string(task_id.trim())).await
    }

    async fn update_state(
        &self,
        task_id: &TurnId,
        state: TaskState,
        updated_at_ms: u64,
    ) -> Result<(), TaskStoreError> {
        let _guard = self.write_lock.lock().await;
        let mut record = self
            .read_task(task_id)
            .await?
            .ok_or_else(|| TaskStoreError::NotFound(task_id.clone()))?;
        record.last_state = state;
        record.updated_at_ms = updated_at_ms;
        self.write_task(&record).await
    }

    async fn link_message(
        &self,
        task_id: &TurnId,
        message_id: &ClientMsgId,
    ) -> Result<(), TaskStoreError> {
        let _guard = self.write_lock.lock().await;
        if self.read_task(task_id).await?.is_none() {
            return Err(TaskStoreError::NotFound(task_id.clone()));
        }
        let message_path = self.message_path(message_id);
        match tokio::fs::metadata(&message_path).await {
            Ok(_) => return Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        if let Some(parent) = message_path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        let tmp = message_path.with_extension("txt.tmp");
        tokio::fs::write(&tmp, task_id.as_str()).await?;
        tokio::fs::rename(&tmp, &message_path).await?;
        Ok(())
    }
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(char::from(DIGITS[usize::from(byte >> 4)]));
        out.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    out
}

/// 共享别名。
pub type SharedTaskStore = std::sync::Arc<dyn TaskStore>;

#[cfg(test)]
#[path = "store_test.rs"]
mod tests;
