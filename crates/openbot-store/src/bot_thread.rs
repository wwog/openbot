//! BotThread 目录：线程身份、参与者、状态与 scope 的唯一可查询索引。
//! 负责 `ensure`（参与者集合冲突/已关闭时拒绝）、读取与关闭；不存消息或事件正文。
//! SQLite 与内存实现共享同一语义；事件日志在 P1-4 单独接入。

use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use openbot_core::{BotId, BotScope, BotThread, BotThreadStatus, ConversationId};
use rusqlite::OptionalExtension;
use tokio::sync::RwLock;

use crate::records::RecordError;
use crate::sqlite::SqliteStore;

/// BotThread 目录错误；网关映射 404/409/503。
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum BotThreadError {
    #[error("invalid bot thread: {0}")]
    Invalid(String),
    #[error("thread is closed: {0}")]
    Closed(String),
    #[error("thread participants do not match: {0}")]
    ParticipantMismatch(String),
    #[error("bot thread store unavailable: {0}")]
    Store(String),
}

/// ensure 的结果；`created` 让调用方只在首次创建时写 `ThreadStarted`。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnsuredBotThread {
    pub thread: BotThread,
    pub created: bool,
}

/// BotThread 目录端口。
#[async_trait]
pub trait BotThreadStore: Send + Sync {
    async fn get(&self, id: &ConversationId) -> Result<Option<BotThread>, BotThreadError>;

    /// 创建或返回已存在的线程；同 id 但参与者不同、或已关闭时拒绝。
    async fn ensure(&self, thread: &BotThread) -> Result<EnsuredBotThread, BotThreadError>;

    /// 关闭线程；已关闭返回 false。
    async fn close(&self, id: &ConversationId, now_ms: u64) -> Result<bool, BotThreadError>;

    /// 列出某 Bot 参与的线程，按更新时间倒序。
    async fn list_for_bot(
        &self,
        bot_id: &BotId,
        limit: usize,
    ) -> Result<Vec<BotThread>, BotThreadError>;

    /// 分配下一个 durable seq；只有 active 线程可写。调用方需持有每线程写锁，
    /// 保证 seq 分配与 JSONL append 的顺序一致。
    async fn next_seq(&self, id: &ConversationId, now_ms: u64) -> Result<u64, BotThreadError>;
}

/// 共享 trait object；组合根注入同一实例给 Supervisor 和 Gateway。
pub type SharedBotThreadStore = Arc<dyn BotThreadStore>;

/// 进程内实现；测试与未配置持久化的组合根使用。
#[derive(Debug, Default)]
pub struct InMemoryBotThreadStore {
    threads: RwLock<HashMap<ConversationId, BotThread>>,
}

impl InMemoryBotThreadStore {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait]
impl BotThreadStore for InMemoryBotThreadStore {
    async fn get(&self, id: &ConversationId) -> Result<Option<BotThread>, BotThreadError> {
        Ok(self.threads.read().await.get(id).cloned())
    }

    async fn ensure(&self, thread: &BotThread) -> Result<EnsuredBotThread, BotThreadError> {
        thread
            .validate()
            .map_err(|error| BotThreadError::Invalid(error.to_string()))?;
        let mut threads = self.threads.write().await;
        if let Some(existing) = threads.get(&thread.id) {
            return merge_existing(existing, thread).map(|thread| EnsuredBotThread {
                thread,
                created: false,
            });
        }
        threads.insert(thread.id.clone(), thread.clone());
        Ok(EnsuredBotThread {
            thread: thread.clone(),
            created: true,
        })
    }

    async fn close(&self, id: &ConversationId, now_ms: u64) -> Result<bool, BotThreadError> {
        let mut threads = self.threads.write().await;
        let Some(thread) = threads.get_mut(id) else {
            return Ok(false);
        };
        if thread.status == BotThreadStatus::Closed {
            return Ok(false);
        }
        thread.status = BotThreadStatus::Closed;
        thread.updated_at_ms = now_ms;
        Ok(true)
    }

    async fn list_for_bot(
        &self,
        bot_id: &BotId,
        limit: usize,
    ) -> Result<Vec<BotThread>, BotThreadError> {
        let mut threads = self
            .threads
            .read()
            .await
            .values()
            .filter(|thread| thread.has_bot(bot_id))
            .cloned()
            .collect::<Vec<_>>();
        threads.sort_by(|left, right| right.updated_at_ms.cmp(&left.updated_at_ms));
        threads.truncate(limit);
        Ok(threads)
    }

    async fn next_seq(&self, id: &ConversationId, now_ms: u64) -> Result<u64, BotThreadError> {
        let mut threads = self.threads.write().await;
        let thread = threads
            .get_mut(id)
            .ok_or_else(|| BotThreadError::Invalid(id.as_str().to_owned()))?;
        if thread.status == BotThreadStatus::Closed {
            return Err(BotThreadError::Closed(id.as_str().to_owned()));
        }
        thread.last_seq = thread.last_seq.saturating_add(1);
        thread.updated_at_ms = now_ms;
        Ok(thread.last_seq)
    }
}

#[async_trait]
impl BotThreadStore for SqliteStore {
    async fn get(&self, id: &ConversationId) -> Result<Option<BotThread>, BotThreadError> {
        let id = id.as_str().to_owned();
        self.call(move |conn| {
            Ok(conn
                .query_row(
                    "SELECT id, participants_json, scope, status, created_at_ms, updated_at_ms, last_seq
                     FROM bot_threads WHERE id = ?1",
                    rusqlite::params![id],
                    row_to_thread,
                )
                .optional()?)
        })
        .await
        .map_err(map_store_error)
    }

    async fn ensure(&self, thread: &BotThread) -> Result<EnsuredBotThread, BotThreadError> {
        thread
            .validate()
            .map_err(|error| BotThreadError::Invalid(error.to_string()))?;
        let requested = thread.clone();
        let id = thread.id.as_str().to_owned();
        let participants = serde_json::to_string(&thread.participants)
            .map_err(|error| BotThreadError::Store(error.to_string()))?;
        let scope = thread.scope.as_str().to_owned();
        let created_at_ms = i64::try_from(thread.created_at_ms).unwrap_or(i64::MAX);
        self.call(move |conn| {
            let inserted = conn.execute(
                "INSERT INTO bot_threads
                 (id, participants_json, scope, status, created_at_ms, updated_at_ms, last_seq)
                 VALUES (?1, ?2, ?3, 'active', ?4, ?4, 0)
                 ON CONFLICT(id) DO NOTHING",
                rusqlite::params![id, participants, scope, created_at_ms],
            )?;
            let existing = conn
                .query_row(
                    "SELECT id, participants_json, scope, status, created_at_ms, updated_at_ms, last_seq
                     FROM bot_threads WHERE id = ?1",
                    rusqlite::params![id],
                    row_to_thread,
                )
                .optional()?;
            let Some(existing) = existing else {
                return Err(RecordError::Db("bot thread vanished after insert".to_owned()));
            };
            Ok((existing, inserted == 1))
        })
        .await
        .map_err(map_store_error)
        .and_then(|(existing, created)| {
            merge_existing(&existing, &requested).map(|thread| EnsuredBotThread {
                thread,
                created: created && existing.same_participants(&requested.participants),
            })
        })
    }

    async fn close(&self, id: &ConversationId, now_ms: u64) -> Result<bool, BotThreadError> {
        let id = id.as_str().to_owned();
        let now_ms = i64::try_from(now_ms).unwrap_or(i64::MAX);
        self.call(move |conn| {
            let rows = conn.execute(
                "UPDATE bot_threads SET status = 'closed', updated_at_ms = ?2
                 WHERE id = ?1 AND status != 'closed'",
                rusqlite::params![id, now_ms],
            )?;
            Ok(rows > 0)
        })
        .await
        .map_err(map_store_error)
    }

    async fn list_for_bot(
        &self,
        bot_id: &BotId,
        limit: usize,
    ) -> Result<Vec<BotThread>, BotThreadError> {
        let bot_id = bot_id.clone();
        self.call(move |conn| {
            let mut statement = conn.prepare(
                "SELECT id, participants_json, scope, status, created_at_ms, updated_at_ms, last_seq
                 FROM bot_threads ORDER BY updated_at_ms DESC",
            )?;
            let rows = statement.query_map([], row_to_thread)?;
            let mut threads = Vec::new();
            for row in rows {
                let thread = row?;
                if thread.has_bot(&bot_id) {
                    threads.push(thread);
                    if threads.len() >= limit {
                        break;
                    }
                }
            }
            Ok(threads)
        })
        .await
        .map_err(map_store_error)
    }

    async fn next_seq(&self, id: &ConversationId, now_ms: u64) -> Result<u64, BotThreadError> {
        let id = id.as_str().to_owned();
        let now_ms = i64::try_from(now_ms).unwrap_or(i64::MAX);
        self.call(move |conn| {
            let changed = conn.execute(
                "UPDATE bot_threads SET last_seq = last_seq + 1, updated_at_ms = ?2
                 WHERE id = ?1 AND status = 'active'",
                rusqlite::params![id, now_ms],
            )?;
            if changed == 0 {
                let status: Option<String> = conn
                    .query_row(
                        "SELECT status FROM bot_threads WHERE id = ?1",
                        rusqlite::params![id],
                        |row| row.get(0),
                    )
                    .optional()?;
                return match status.as_deref() {
                    Some("closed") => Err(RecordError::Invalid(format!("closed_thread:{id}"))),
                    _ => Err(RecordError::Invalid(format!("missing_thread:{id}"))),
                };
            }
            let seq: i64 = conn.query_row(
                "SELECT last_seq FROM bot_threads WHERE id = ?1",
                rusqlite::params![id],
                |row| row.get(0),
            )?;
            Ok(u64::try_from(seq).unwrap_or(0))
        })
        .await
        .map_err(|error| match error {
            RecordError::Invalid(message) if message.starts_with("closed_thread:") => {
                BotThreadError::Closed(message.trim_start_matches("closed_thread:").to_owned())
            }
            other => map_store_error(other),
        })
    }
}

/// 同 id 的第二次 ensure：参与者一致才复用；关闭后拒绝写入。
fn merge_existing(
    existing: &BotThread,
    requested: &BotThread,
) -> Result<BotThread, BotThreadError> {
    if !existing.same_participants(&requested.participants) {
        return Err(BotThreadError::ParticipantMismatch(
            requested.id.as_str().to_owned(),
        ));
    }
    if existing.status == BotThreadStatus::Closed {
        return Err(BotThreadError::Closed(requested.id.as_str().to_owned()));
    }
    Ok(existing.clone())
}

fn row_to_thread(row: &rusqlite::Row<'_>) -> rusqlite::Result<BotThread> {
    let id: String = row.get(0)?;
    let participants_json: String = row.get(1)?;
    let scope: String = row.get(2)?;
    let status: String = row.get(3)?;
    let created_at_ms: i64 = row.get(4)?;
    let updated_at_ms: i64 = row.get(5)?;
    let last_seq: i64 = row.get(6)?;
    let participants = serde_json::from_str(&participants_json).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(1, rusqlite::types::Type::Text, Box::new(error))
    })?;
    let scope = BotScope::new(scope).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(2, rusqlite::types::Type::Text, Box::new(error))
    })?;
    let status = match status.as_str() {
        "active" => BotThreadStatus::Active,
        "closed" => BotThreadStatus::Closed,
        other => {
            return Err(rusqlite::Error::FromSqlConversionFailure(
                3,
                rusqlite::types::Type::Text,
                Box::new(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("unknown bot thread status: {other}"),
                )),
            ));
        }
    };
    Ok(BotThread {
        id: ConversationId::from_string(id),
        participants,
        scope,
        status,
        created_at_ms: u64::try_from(created_at_ms).unwrap_or(0),
        updated_at_ms: u64::try_from(updated_at_ms).unwrap_or(0),
        last_seq: u64::try_from(last_seq).unwrap_or(0),
    })
}

fn map_store_error(error: RecordError) -> BotThreadError {
    match error {
        RecordError::Invalid(message) => BotThreadError::Invalid(message),
        other => BotThreadError::Store(other.to_string()),
    }
}

#[cfg(test)]
#[path = "bot_thread_test.rs"]
mod tests;
