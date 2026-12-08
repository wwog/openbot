//! BotThread durable 事件日志：每 thread 一个 JSONL，append + fsync。
//! seq 由 `BotThreadStore` 的 `last_seq` 单调分配，与文件 append 在同一 per-thread 写锁内。
//! 不负责 SSE/投影；只保证 `(thread_id, seq)` 唯一且可回放。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use openbot_core::{BotThreadEvent, BotThreadEventKind, BotTurnId, ConversationId};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt, SeekFrom};
use tokio::sync::RwLock;

use crate::bot_thread::SharedBotThreadStore;

/// 日志错误；append 失败由调用方决定是否影响 turn。
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum BotThreadLogError {
    #[error("invalid bot thread log record: {0}")]
    Invalid(String),
    #[error("bot thread log io error: {0}")]
    Io(String),
    #[error("bot thread log store error: {0}")]
    Store(String),
}

impl From<std::io::Error> for BotThreadLogError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error.to_string())
    }
}

impl From<crate::BotThreadError> for BotThreadLogError {
    fn from(error: crate::BotThreadError) -> Self {
        Self::Store(error.to_string())
    }
}

/// durable 日志端口；追加是唯一写入口。
#[async_trait]
pub trait BotThreadLog: Send + Sync {
    async fn append(
        &self,
        thread_id: &ConversationId,
        ts: u64,
        turn_id: Option<BotTurnId>,
        parent_turn_id: Option<BotTurnId>,
        kind: BotThreadEventKind,
    ) -> Result<BotThreadEvent, BotThreadLogError>;

    /// 回放 `seq > after_seq` 的事件；`limit` 为上限。
    async fn after(
        &self,
        thread_id: &ConversationId,
        after_seq: u64,
        limit: usize,
    ) -> Result<Vec<BotThreadEvent>, BotThreadLogError>;

    /// 最近 `limit` 条事件，按 seq 升序。
    async fn recent(
        &self,
        thread_id: &ConversationId,
        limit: usize,
    ) -> Result<Vec<BotThreadEvent>, BotThreadLogError>;
}

pub type SharedBotThreadLog = Arc<dyn BotThreadLog>;

/// 文件实现：`root/{thread_id}/events.jsonl`。
pub struct FileBotThreadLog {
    root: PathBuf,
    threads: SharedBotThreadStore,
    locks: Mutex<HashMap<ConversationId, Arc<tokio::sync::Mutex<()>>>>,
}

impl FileBotThreadLog {
    #[must_use]
    pub fn new(root: impl Into<PathBuf>, threads: SharedBotThreadStore) -> Self {
        Self {
            root: root.into(),
            threads,
            locks: Mutex::new(HashMap::new()),
        }
    }

    fn path_for(&self, thread_id: &ConversationId) -> Result<PathBuf, BotThreadLogError> {
        let id = thread_id.as_str();
        let safe = !id.is_empty()
            && id
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-');
        if !safe {
            return Err(BotThreadLogError::Invalid(id.to_owned()));
        }
        Ok(self.root.join(id).join("events.jsonl"))
    }

    fn lock_for(&self, thread_id: &ConversationId) -> Arc<tokio::sync::Mutex<()>> {
        let mut locks = self
            .locks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        locks
            .entry(thread_id.clone())
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone()
    }
}

#[async_trait]
impl BotThreadLog for FileBotThreadLog {
    async fn append(
        &self,
        thread_id: &ConversationId,
        ts: u64,
        turn_id: Option<BotTurnId>,
        parent_turn_id: Option<BotTurnId>,
        kind: BotThreadEventKind,
    ) -> Result<BotThreadEvent, BotThreadLogError> {
        let lock = self.lock_for(thread_id);
        let _guard = lock.lock().await;
        // seq 分配与 append 必须在同一写锁内，否则并发 append 可能落盘乱序。
        let seq = self.threads.next_seq(thread_id, ts).await?;
        let event = BotThreadEvent::new(thread_id.clone(), seq, ts, turn_id, parent_turn_id, kind);
        let line = serde_json::to_string(&event)
            .map_err(|error| BotThreadLogError::Invalid(error.to_string()))?;
        let path = self.path_for(thread_id)?;
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        truncate_partial_tail(&path).await?;
        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .await?;
        file.write_all(line.as_bytes()).await?;
        file.write_all(b"\n").await?;
        file.sync_data().await?;
        Ok(event)
    }

    async fn after(
        &self,
        thread_id: &ConversationId,
        after_seq: u64,
        limit: usize,
    ) -> Result<Vec<BotThreadEvent>, BotThreadLogError> {
        let path = self.path_for(thread_id)?;
        let events = read_events(&path).await?;
        Ok(events
            .into_iter()
            .filter(|event| event.seq > after_seq)
            .take(limit)
            .collect())
    }

    async fn recent(
        &self,
        thread_id: &ConversationId,
        limit: usize,
    ) -> Result<Vec<BotThreadEvent>, BotThreadLogError> {
        let path = self.path_for(thread_id)?;
        let events = read_events(&path).await?;
        let start = events.len().saturating_sub(limit);
        Ok(events[start..].to_vec())
    }
}

/// 进程内实现；测试与未配置持久化目录的组合根使用。
#[derive(Debug, Default)]
pub struct MemoryBotThreadLog {
    events: RwLock<HashMap<ConversationId, Vec<BotThreadEvent>>>,
}

impl MemoryBotThreadLog {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait]
impl BotThreadLog for MemoryBotThreadLog {
    async fn append(
        &self,
        thread_id: &ConversationId,
        ts: u64,
        turn_id: Option<BotTurnId>,
        parent_turn_id: Option<BotTurnId>,
        kind: BotThreadEventKind,
    ) -> Result<BotThreadEvent, BotThreadLogError> {
        let mut events = self.events.write().await;
        let entries = events.entry(thread_id.clone()).or_default();
        let seq = entries
            .last()
            .map_or(1, |event| event.seq.saturating_add(1));
        let event = BotThreadEvent::new(thread_id.clone(), seq, ts, turn_id, parent_turn_id, kind);
        entries.push(event.clone());
        Ok(event)
    }

    async fn after(
        &self,
        thread_id: &ConversationId,
        after_seq: u64,
        limit: usize,
    ) -> Result<Vec<BotThreadEvent>, BotThreadLogError> {
        let events = self.events.read().await;
        Ok(events
            .get(thread_id)
            .map(|entries| {
                entries
                    .iter()
                    .filter(|event| event.seq > after_seq)
                    .take(limit)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default())
    }

    async fn recent(
        &self,
        thread_id: &ConversationId,
        limit: usize,
    ) -> Result<Vec<BotThreadEvent>, BotThreadLogError> {
        let events = self.events.read().await;
        Ok(events
            .get(thread_id)
            .map(|entries| {
                let start = entries.len().saturating_sub(limit);
                entries[start..].to_vec()
            })
            .unwrap_or_default())
    }
}

/// 只接受以换行结束的完整行；崩溃留下的半行在下次 append 前截断。
/// 只读文件尾部，避免长线程每次 append 都全量扫描。
async fn truncate_partial_tail(path: &Path) -> Result<(), BotThreadLogError> {
    let mut file = match tokio::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .await
    {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    let len = file.metadata().await?.len();
    if len == 0 {
        return Ok(());
    }
    file.seek(SeekFrom::End(-1)).await?;
    let mut last = [0_u8; 1];
    file.read_exact(&mut last).await?;
    if last[0] == b'\n' {
        return Ok(());
    }
    let mut pos = len;
    let mut valid_len = 0_u64;
    while pos > 0 {
        let chunk = pos.min(8_192);
        pos -= chunk;
        file.seek(SeekFrom::Start(pos)).await?;
        let mut buffer = vec![0_u8; usize::try_from(chunk).unwrap_or(8_192)];
        file.read_exact(&mut buffer).await?;
        if let Some(index) = buffer.iter().rposition(|byte| *byte == b'\n') {
            valid_len = pos + u64::try_from(index).unwrap_or(0) + 1;
            break;
        }
    }
    file.set_len(valid_len).await?;
    file.sync_data().await?;
    Ok(())
}

/// 只接受以换行结束的完整行；回放时跳过半行。
async fn read_events(path: &Path) -> Result<Vec<BotThreadEvent>, BotThreadLogError> {
    let contents = match tokio::fs::read_to_string(path).await {
        Ok(contents) => contents,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let mut events = Vec::new();
    for line in contents.split_inclusive('\n') {
        if !line.ends_with('\n') {
            continue;
        }
        let line = line.trim_end_matches(['\r', '\n']);
        if line.trim().is_empty() {
            continue;
        }
        match serde_json::from_str::<BotThreadEvent>(line) {
            Ok(event) => events.push(event),
            Err(error) => {
                return Err(BotThreadLogError::Invalid(format!(
                    "corrupt bot thread event: {error}"
                )));
            }
        }
    }
    events.sort_by_key(|event| event.seq);
    Ok(events)
}

#[cfg(test)]
#[path = "bot_thread_log_test.rs"]
mod tests;
