//! 文件日志：每 session 一个 append-only JSONL 文件，批次写完再 fsync。
//! 负责重启后从最后一个完整 seq 恢复；尾部半条记录丢弃，中间损坏报错。
//! 不负责 seq 分配、快照和压缩；这些由 writer/后续存储层处理。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use openbot_core::{EventEnvelope, SessionId};
use tokio::fs::{File, OpenOptions};
use tokio::io::AsyncWriteExt;
use tokio::sync::Mutex;

use crate::log::{LogError, SessionLog, validate_batch};

const LOG_FILE: &str = "events.jsonl";

/// 每 session 的分段日志文件。
pub struct FileSessionLog {
    root: PathBuf,
    sessions: Mutex<HashMap<SessionId, Arc<Mutex<SessionFile>>>>,
}

struct SessionFile {
    file: File,
    path: PathBuf,
    last_seq: u64,
}

impl std::fmt::Debug for FileSessionLog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileSessionLog")
            .field("root", &self.root)
            .finish_non_exhaustive()
    }
}

impl FileSessionLog {
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            sessions: Mutex::new(HashMap::new()),
        }
    }

    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    async fn open(&self, session: &SessionId) -> Result<Arc<Mutex<SessionFile>>, LogError> {
        let mut sessions = self.sessions.lock().await;
        if let Some(handle) = sessions.get(session) {
            return Ok(handle.clone());
        }

        let dir = session_dir(&self.root, session)?;
        tokio::fs::create_dir_all(&dir).await?;
        let path = dir.join(LOG_FILE);
        let scan = scan_events(&path, session).await?;
        let last_seq = scan.events.last().map_or(0, |event| event.seq);
        // 崩溃留下的半条记录必须先截掉；否则下一次 append 会把它和新记录
        // 拼成一条坏行，日志从此无法恢复。
        let file_len = match tokio::fs::metadata(&path).await {
            Ok(metadata) => metadata.len(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => 0,
            Err(error) => return Err(error.into()),
        };
        if scan.valid_len < file_len {
            let raw = OpenOptions::new().write(true).open(&path).await?;
            raw.set_len(scan.valid_len).await?;
            raw.sync_data().await?;
        }
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .await?;
        let handle = Arc::new(Mutex::new(SessionFile {
            file,
            path,
            last_seq,
        }));
        sessions.insert(session.clone(), handle.clone());
        Ok(handle)
    }
}

#[async_trait]
impl SessionLog for FileSessionLog {
    async fn last_seq(&self, session: &SessionId) -> Result<u64, LogError> {
        let handle = self.open(session).await?;
        let file = handle.lock().await;
        Ok(file.last_seq)
    }

    async fn append(&self, session: &SessionId, events: &[EventEnvelope]) -> Result<(), LogError> {
        if events.is_empty() {
            return Ok(());
        }
        let handle = self.open(session).await?;
        let mut file = handle.lock().await;
        validate_batch(session, file.last_seq, events)?;

        let mut buffer = String::new();
        for event in events {
            let line = serde_json::to_string(event).map_err(|error| LogError::Schema {
                seq: event.seq,
                message: error.to_string(),
            })?;
            buffer.push_str(&line);
            buffer.push('\n');
        }
        file.file.write_all(buffer.as_bytes()).await?;
        file.file.flush().await?;
        // writer 已按批合并；这里 fsync 保证 committed 事件真的落地。
        file.file.sync_data().await?;
        file.last_seq = events.last().map_or(file.last_seq, |event| event.seq);
        Ok(())
    }

    async fn read_from(
        &self,
        session: &SessionId,
        from_seq: u64,
    ) -> Result<Vec<EventEnvelope>, LogError> {
        let handle = self.open(session).await?;
        let file = handle.lock().await;
        let scan = scan_events(&file.path, session).await?;
        Ok(scan
            .events
            .into_iter()
            .filter(|event| event.seq >= from_seq)
            .collect())
    }
}

fn session_dir(root: &Path, session: &SessionId) -> Result<PathBuf, LogError> {
    let id = session.as_str();
    let safe = !id.is_empty()
        && id
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-');
    if !safe {
        return Err(LogError::UnsafeSessionId(id.to_owned()));
    }
    Ok(root.join("sessions").join(id))
}

struct LogScan {
    events: Vec<EventEnvelope>,
    valid_len: u64,
}

async fn scan_events(path: &Path, session: &SessionId) -> Result<LogScan, LogError> {
    let contents = match tokio::fs::read_to_string(path).await {
        Ok(contents) => contents,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(LogScan {
                events: Vec::new(),
                valid_len: 0,
            });
        }
        Err(error) => return Err(error.into()),
    };

    let mut events = Vec::new();
    let mut valid_len = 0_u64;
    for (index, segment) in contents.split_inclusive('\n').enumerate() {
        let line_number = index + 1;
        let complete_line = segment.ends_with('\n');
        let line = segment.strip_suffix('\n').unwrap_or(segment);
        if line.trim().is_empty() {
            valid_len = valid_len.saturating_add(segment.len() as u64);
            continue;
        }
        let event: EventEnvelope = match serde_json::from_str(line) {
            Ok(event) => event,
            Err(error) => {
                if complete_line {
                    return Err(LogError::Corrupt {
                        line: line_number,
                        message: error.to_string(),
                    });
                }
                // 崩溃时最后一行可能只写了一半；按最后一个完整 seq 恢复。
                break;
            }
        };
        let seq = event.seq;
        let event = event
            .upcast_for_replay()
            .map_err(|error| LogError::Schema {
                seq,
                message: error.to_string(),
            })?;
        if event.session_id != *session {
            return Err(LogError::Corrupt {
                line: line_number,
                message: format!("event belongs to session {}", event.session_id),
            });
        }
        events.push(event);
        valid_len = valid_len.saturating_add(segment.len() as u64);
    }

    // 中间缺号说明文件被截断或被并发写坏；不能假装恢复成功。
    let mut expected = 1;
    for event in &events {
        if event.seq != expected {
            return Err(LogError::Sequence {
                expected,
                actual: event.seq,
            });
        }
        expected += 1;
    }
    Ok(LogScan { events, valid_len })
}

#[cfg(test)]
#[path = "file_log_test.rs"]
mod tests;
