//! SessionLog 端口与内存实现。
//! 负责按 seq 校验追加、回放；不负责分配 seq（SessionWriter 独占）。
//! 文件实现见 `file_log.rs`，两者共享同一组不变量测试。

use std::collections::HashMap;

use async_trait::async_trait;
use openbot_core::{EventEnvelope, SessionId};
use tokio::sync::RwLock;

/// 日志错误；损坏的中间记录和 seq 回退都必须报错。
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum LogError {
    #[error("io error: {0}")]
    Io(String),
    #[error("event schema error at seq {seq}: {message}")]
    Schema { seq: u64, message: String },
    #[error("sequence gap: expected {expected}, got {actual}")]
    Sequence { expected: u64, actual: u64 },
    #[error("session id {0:?} is not a safe path component")]
    UnsafeSessionId(String),
    #[error("corrupt log at line {line}: {message}")]
    Corrupt { line: usize, message: String },
}

impl From<std::io::Error> for LogError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error.to_string())
    }
}

/// append-only 事件日志。
#[async_trait]
pub trait SessionLog: Send + Sync {
    /// 已落盘的最大 seq；空日志返回 0。
    async fn last_seq(&self, session: &SessionId) -> Result<u64, LogError>;

    /// 追加一批事件；调用方必须提供连续 seq，从 last_seq+1 开始。
    async fn append(&self, session: &SessionId, events: &[EventEnvelope]) -> Result<(), LogError>;

    /// 读取 seq >= from_seq 的事件，按 seq 升序。
    async fn read_from(
        &self,
        session: &SessionId,
        from_seq: u64,
    ) -> Result<Vec<EventEnvelope>, LogError>;

    /// 读取完整日志；恢复和重建投影用。
    async fn read_all(&self, session: &SessionId) -> Result<Vec<EventEnvelope>, LogError> {
        self.read_from(session, 1).await
    }
}

/// 进程内日志；测试和嵌入式临时会话用。
#[derive(Debug, Default)]
pub struct MemorySessionLog {
    sessions: RwLock<HashMap<SessionId, Vec<EventEnvelope>>>,
}

impl MemorySessionLog {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait]
impl SessionLog for MemorySessionLog {
    async fn last_seq(&self, session: &SessionId) -> Result<u64, LogError> {
        let sessions = self.sessions.read().await;
        Ok(sessions
            .get(session)
            .and_then(|events| events.last())
            .map_or(0, |event| event.seq))
    }

    async fn append(&self, session: &SessionId, events: &[EventEnvelope]) -> Result<(), LogError> {
        if events.is_empty() {
            return Ok(());
        }
        let mut sessions = self.sessions.write().await;
        let stored = sessions.entry(session.clone()).or_default();
        let mut expected = stored.last().map_or(1, |event| event.seq + 1);
        for event in events {
            event.validate().map_err(|error| LogError::Schema {
                seq: event.seq,
                message: error.to_string(),
            })?;
            if event.session_id != *session {
                return Err(LogError::Corrupt {
                    line: 0,
                    message: format!(
                        "event session {} does not match log session {session}",
                        event.session_id
                    ),
                });
            }
            if event.seq != expected {
                return Err(LogError::Sequence {
                    expected,
                    actual: event.seq,
                });
            }
            stored.push(event.clone());
            expected += 1;
        }
        Ok(())
    }

    async fn read_from(
        &self,
        session: &SessionId,
        from_seq: u64,
    ) -> Result<Vec<EventEnvelope>, LogError> {
        let sessions = self.sessions.read().await;
        let Some(events) = sessions.get(session) else {
            return Ok(Vec::new());
        };
        let mut result = Vec::new();
        let mut expected = 1;
        for event in events {
            if event.seq != expected {
                return Err(LogError::Sequence {
                    expected,
                    actual: event.seq,
                });
            }
            expected += 1;
            if event.seq >= from_seq {
                result.push(event.clone());
            }
        }
        Ok(result)
    }
}

/// 校验一批事件是否可从 `last` 继续；writer 和测试共用。
pub fn validate_batch(
    session: &SessionId,
    last: u64,
    events: &[EventEnvelope],
) -> Result<(), LogError> {
    let mut expected = last + 1;
    for event in events {
        event.validate().map_err(|error| LogError::Schema {
            seq: event.seq,
            message: error.to_string(),
        })?;
        if event.session_id != *session {
            return Err(LogError::Corrupt {
                line: 0,
                message: format!(
                    "event session {} does not match log session {session}",
                    event.session_id
                ),
            });
        }
        if event.seq != expected {
            return Err(LogError::Sequence {
                expected,
                actual: event.seq,
            });
        }
        expected += 1;
    }
    Ok(())
}

#[cfg(test)]
#[path = "log_test.rs"]
mod tests;
