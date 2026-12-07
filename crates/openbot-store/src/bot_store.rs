//! Bot 持久化：conversation 最近消息 + conversation→session 绑定。
//! 消息是 Bot 路由的读模型，不是 Session transcript；绑定带 TTL，重启可恢复。
//! 不负责 Bot 决策、模型调用或 session dispatch。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use async_trait::async_trait;
use openbot_core::{ConversationId, SessionId};
use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex, RwLock};

/// conversation 中的消息来源。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConversationRole {
    User,
    Bot,
}

/// 一条 Bot conversation 消息；seq 在每个 conversation 内单调。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationMessage {
    pub seq: u64,
    pub conversation: ConversationId,
    pub role: ConversationRole,
    pub text: String,
    pub at_ms: u64,
}

/// conversation→session 绑定；`expires_at_ms` 由 Bot 检查。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Binding {
    pub conversation: ConversationId,
    pub session_id: SessionId,
    pub updated_at_ms: u64,
    pub expires_at_ms: u64,
}

/// Bot store 错误。
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum BotStoreError {
    #[error("io error: {0}")]
    Io(String),
    #[error("invalid bot store record: {0}")]
    Invalid(String),
    #[error("conversation id {0:?} is not a safe path component")]
    UnsafeConversationId(String),
}

impl From<std::io::Error> for BotStoreError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error.to_string())
    }
}

/// conversation 读模型端口。
#[async_trait]
pub trait ConversationStore: Send + Sync {
    async fn append(
        &self,
        conversation: &ConversationId,
        role: ConversationRole,
        text: &str,
        at_ms: u64,
    ) -> Result<ConversationMessage, BotStoreError>;

    async fn recent(
        &self,
        conversation: &ConversationId,
        limit: usize,
    ) -> Result<Vec<ConversationMessage>, BotStoreError>;
}

/// 绑定端口。
#[async_trait]
pub trait BindingStore: Send + Sync {
    async fn get(&self, conversation: &ConversationId) -> Result<Option<Binding>, BotStoreError>;
    async fn put(&self, binding: &Binding) -> Result<(), BotStoreError>;
    async fn remove(&self, conversation: &ConversationId) -> Result<(), BotStoreError>;
}

/// 进程内 conversation store。
#[derive(Debug, Default)]
pub struct MemoryConversationStore {
    messages: RwLock<HashMap<ConversationId, Vec<ConversationMessage>>>,
}

impl MemoryConversationStore {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait]
impl ConversationStore for MemoryConversationStore {
    async fn append(
        &self,
        conversation: &ConversationId,
        role: ConversationRole,
        text: &str,
        at_ms: u64,
    ) -> Result<ConversationMessage, BotStoreError> {
        let mut messages = self.messages.write().await;
        let entries = messages.entry(conversation.clone()).or_default();
        let message = ConversationMessage {
            seq: u64::try_from(entries.len())
                .unwrap_or(u64::MAX)
                .saturating_add(1),
            conversation: conversation.clone(),
            role,
            text: text.to_owned(),
            at_ms,
        };
        entries.push(message.clone());
        Ok(message)
    }

    async fn recent(
        &self,
        conversation: &ConversationId,
        limit: usize,
    ) -> Result<Vec<ConversationMessage>, BotStoreError> {
        let messages = self.messages.read().await;
        let Some(entries) = messages.get(conversation) else {
            return Ok(Vec::new());
        };
        let start = entries.len().saturating_sub(limit);
        Ok(entries[start..].to_vec())
    }
}

/// 进程内绑定 store。
#[derive(Debug, Default)]
pub struct MemoryBindingStore {
    bindings: RwLock<HashMap<ConversationId, Binding>>,
}

impl MemoryBindingStore {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait]
impl BindingStore for MemoryBindingStore {
    async fn get(&self, conversation: &ConversationId) -> Result<Option<Binding>, BotStoreError> {
        Ok(self.bindings.read().await.get(conversation).cloned())
    }

    async fn put(&self, binding: &Binding) -> Result<(), BotStoreError> {
        self.bindings
            .write()
            .await
            .insert(binding.conversation.clone(), binding.clone());
        Ok(())
    }

    async fn remove(&self, conversation: &ConversationId) -> Result<(), BotStoreError> {
        self.bindings.write().await.remove(conversation);
        Ok(())
    }
}

/// 文件 conversation store：每 conversation 一个 JSONL，append 后 fsync。
#[derive(Debug)]
pub struct FileConversationStore {
    root: PathBuf,
    write_lock: Mutex<()>,
}

impl FileConversationStore {
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            write_lock: Mutex::new(()),
        }
    }

    fn path_for(&self, conversation: &ConversationId) -> Result<PathBuf, BotStoreError> {
        Ok(conversation_dir(&self.root, conversation)?.join("messages.jsonl"))
    }
}

#[async_trait]
impl ConversationStore for FileConversationStore {
    async fn append(
        &self,
        conversation: &ConversationId,
        role: ConversationRole,
        text: &str,
        at_ms: u64,
    ) -> Result<ConversationMessage, BotStoreError> {
        let _guard = self.write_lock.lock().await;
        let path = self.path_for(conversation)?;
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        let scan = scan_messages(&path).await?;
        if scan.valid_len < file_len(&path).await? {
            let raw = tokio::fs::OpenOptions::new()
                .write(true)
                .open(&path)
                .await?;
            raw.set_len(scan.valid_len).await?;
            raw.sync_data().await?;
        }
        let message = ConversationMessage {
            seq: scan.messages.last().map_or(1, |message| message.seq + 1),
            conversation: conversation.clone(),
            role,
            text: text.to_owned(),
            at_ms,
        };
        let mut line = serde_json::to_string(&message)
            .map_err(|error| BotStoreError::Invalid(error.to_string()))?;
        line.push('\n');
        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .await?;
        use tokio::io::AsyncWriteExt;
        file.write_all(line.as_bytes()).await?;
        file.flush().await?;
        file.sync_data().await?;
        Ok(message)
    }

    async fn recent(
        &self,
        conversation: &ConversationId,
        limit: usize,
    ) -> Result<Vec<ConversationMessage>, BotStoreError> {
        let _guard = self.write_lock.lock().await;
        let path = self.path_for(conversation)?;
        let scan = scan_messages(&path).await?;
        let start = scan.messages.len().saturating_sub(limit);
        Ok(scan.messages[start..].to_vec())
    }
}

/// 文件绑定 store：每 conversation 一个 JSON，tmp+rename 写入。
#[derive(Debug)]
pub struct FileBindingStore {
    root: PathBuf,
    write_lock: Mutex<()>,
}

impl FileBindingStore {
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            write_lock: Mutex::new(()),
        }
    }

    fn path_for(&self, conversation: &ConversationId) -> Result<PathBuf, BotStoreError> {
        Ok(conversation_dir(&self.root, conversation)?.join("binding.json"))
    }
}

#[async_trait]
impl BindingStore for FileBindingStore {
    async fn get(&self, conversation: &ConversationId) -> Result<Option<Binding>, BotStoreError> {
        let path = self.path_for(conversation)?;
        let bytes = match tokio::fs::read(&path).await {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let binding: Binding = serde_json::from_slice(&bytes)
            .map_err(|error| BotStoreError::Invalid(error.to_string()))?;
        if binding.conversation != *conversation {
            return Err(BotStoreError::Invalid(format!(
                "binding conversation {} does not match {}",
                binding.conversation, conversation
            )));
        }
        Ok(Some(binding))
    }

    async fn put(&self, binding: &Binding) -> Result<(), BotStoreError> {
        let _guard = self.write_lock.lock().await;
        let path = self.path_for(&binding.conversation)?;
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        let bytes = serde_json::to_vec_pretty(binding)
            .map_err(|error| BotStoreError::Invalid(error.to_string()))?;
        let tmp = path.with_extension("json.tmp");
        tokio::fs::write(&tmp, bytes).await?;
        tokio::fs::rename(&tmp, &path).await?;
        Ok(())
    }

    async fn remove(&self, conversation: &ConversationId) -> Result<(), BotStoreError> {
        let _guard = self.write_lock.lock().await;
        let path = self.path_for(conversation)?;
        match tokio::fs::remove_file(&path).await {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.into()),
        }
    }
}

fn conversation_dir(root: &Path, conversation: &ConversationId) -> Result<PathBuf, BotStoreError> {
    let id = conversation.as_str();
    let safe = !id.is_empty()
        && id
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-');
    if !safe {
        return Err(BotStoreError::UnsafeConversationId(id.to_owned()));
    }
    Ok(root.join("bots").join("conversations").join(id))
}

struct MessageScan {
    messages: Vec<ConversationMessage>,
    valid_len: u64,
}

async fn scan_messages(path: &Path) -> Result<MessageScan, BotStoreError> {
    let contents = match tokio::fs::read_to_string(path).await {
        Ok(contents) => contents,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(MessageScan {
                messages: Vec::new(),
                valid_len: 0,
            });
        }
        Err(error) => return Err(error.into()),
    };
    let mut messages = Vec::new();
    let mut valid_len = 0_u64;
    for segment in contents.split_inclusive('\n') {
        let complete = segment.ends_with('\n');
        let line = segment.strip_suffix('\n').unwrap_or(segment);
        if line.trim().is_empty() {
            valid_len = valid_len.saturating_add(segment.len() as u64);
            continue;
        }
        match serde_json::from_str::<ConversationMessage>(line) {
            Ok(message) => {
                messages.push(message);
                valid_len = valid_len.saturating_add(segment.len() as u64);
            }
            Err(error) => {
                if complete {
                    return Err(BotStoreError::Invalid(error.to_string()));
                }
                break;
            }
        }
    }
    Ok(MessageScan {
        messages,
        valid_len,
    })
}

async fn file_len(path: &Path) -> Result<u64, BotStoreError> {
    match tokio::fs::metadata(path).await {
        Ok(metadata) => Ok(metadata.len()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(0),
        Err(error) => Err(error.into()),
    }
}

/// 共享所有权别名。
pub type SharedBindingStore = std::sync::Arc<dyn BindingStore>;
pub type SharedConversationStore = std::sync::Arc<dyn ConversationStore>;

#[cfg(test)]
#[path = "bot_store_test.rs"]
mod tests;
