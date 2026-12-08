//! MemoryStore 端口与内存/文件实现。
//! provenance 必须由调用方提供；recall 不跨 scope。
//! 文件实现 append-only，尾部半条丢弃；召回时按关键词命中数 + 时间排序。

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use async_trait::async_trait;
use openbot_core::{AgentRef, BotId, ClientMsgId, ConversationId, MemoryId};
use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex, RwLock};

/// 记忆作用域；查询只命中同一 scope。
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MemoryScope {
    Global,
    Agent { agent: AgentRef },
    Bot { bot: BotId },
    Conversation { conversation: ConversationId },
}

/// 记忆来源；审计/删除/回放都靠它。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryProvenance {
    pub source: String,
    #[serde(default)]
    pub conversation: Option<ConversationId>,
    #[serde(default)]
    pub message_id: Option<ClientMsgId>,
    #[serde(default)]
    pub bot_id: Option<BotId>,
    #[serde(default)]
    pub model: Option<String>,
}

impl MemoryProvenance {
    #[must_use]
    pub fn new(source: impl Into<String>) -> Self {
        Self {
            source: source.into(),
            conversation: None,
            message_id: None,
            bot_id: None,
            model: None,
        }
    }
}

/// 待写入事实；id 由 store 生成。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryDraft {
    pub scope: MemoryScope,
    pub text: String,
    pub provenance: MemoryProvenance,
    pub created_at_ms: u64,
    #[serde(default)]
    pub tags: Vec<String>,
}

/// 已写入事实。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryFact {
    pub id: MemoryId,
    pub scope: MemoryScope,
    pub text: String,
    pub provenance: MemoryProvenance,
    pub created_at_ms: u64,
    pub tags: Vec<String>,
}

impl MemoryFact {
    /// 召回；空白 query 返回最近事实。
    fn matches(&self, query_tokens: &[String]) -> u32 {
        if query_tokens.is_empty() {
            return 1;
        }
        let text = self.text.to_lowercase();
        query_tokens
            .iter()
            .filter(|token| text.contains(token.as_str()))
            .count() as u32
    }
}

/// 记忆错误。
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum MemoryError {
    #[error("memory text must be non-empty and <= {max} chars")]
    InvalidText { max: usize },
    #[error("io error: {0}")]
    Io(String),
    #[error("corrupt memory record: {0}")]
    Corrupt(String),
}

impl From<std::io::Error> for MemoryError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error.to_string())
    }
}

/// 记忆端口。
#[async_trait]
pub trait MemoryStore: Send + Sync {
    async fn write(&self, draft: MemoryDraft) -> Result<MemoryFact, MemoryError>;
    async fn recall(
        &self,
        scope: &MemoryScope,
        query: &str,
        limit: usize,
    ) -> Result<Vec<MemoryFact>, MemoryError>;
    async fn list(&self, scope: &MemoryScope, limit: usize)
    -> Result<Vec<MemoryFact>, MemoryError>;
}

const MAX_TEXT_CHARS: usize = 16_384;

fn validate(draft: &MemoryDraft) -> Result<(), MemoryError> {
    let chars = draft.text.trim().chars().count();
    if chars == 0 || chars > MAX_TEXT_CHARS {
        return Err(MemoryError::InvalidText {
            max: MAX_TEXT_CHARS,
        });
    }
    Ok(())
}

fn query_tokens(query: &str) -> Vec<String> {
    let mut tokens = HashSet::new();
    for token in query
        .to_lowercase()
        .split(|ch: char| !ch.is_alphanumeric() && ch != '_')
        .filter(|token| !token.is_empty())
    {
        tokens.insert(token.to_owned());
        // 中文没有空格；用字符 bigram 让「偏好中文」能命中「我更偏好中文吗」。
        if token.chars().any(is_cjk) {
            let chars = token.chars().collect::<Vec<_>>();
            for window in chars.windows(2) {
                tokens.insert(window.iter().collect::<String>());
            }
        }
    }
    tokens.into_iter().collect()
}

fn is_cjk(ch: char) -> bool {
    matches!(ch as u32, 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF)
}

fn rank(mut facts: Vec<MemoryFact>, query: &str, limit: usize) -> Vec<MemoryFact> {
    let tokens = query_tokens(query);
    facts.retain(|fact| fact.matches(&tokens) > 0 || tokens.is_empty());
    facts.sort_by(|a, b| {
        b.matches(&tokens)
            .cmp(&a.matches(&tokens))
            .then_with(|| b.created_at_ms.cmp(&a.created_at_ms))
            .then_with(|| b.id.cmp(&a.id))
    });
    facts.truncate(limit);
    facts
}

/// 进程内实现。
#[derive(Debug, Default)]
pub struct MemoryStoreMemory {
    facts: RwLock<HashMap<MemoryScope, Vec<MemoryFact>>>,
}

impl MemoryStoreMemory {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait]
impl MemoryStore for MemoryStoreMemory {
    async fn write(&self, draft: MemoryDraft) -> Result<MemoryFact, MemoryError> {
        validate(&draft)?;
        let fact = MemoryFact {
            id: MemoryId::generate(),
            scope: draft.scope,
            text: draft.text.trim().to_owned(),
            provenance: draft.provenance,
            created_at_ms: draft.created_at_ms,
            tags: draft.tags,
        };
        self.facts
            .write()
            .await
            .entry(fact.scope.clone())
            .or_default()
            .push(fact.clone());
        Ok(fact)
    }

    async fn recall(
        &self,
        scope: &MemoryScope,
        query: &str,
        limit: usize,
    ) -> Result<Vec<MemoryFact>, MemoryError> {
        let facts = self.facts.read().await;
        Ok(rank(
            facts.get(scope).cloned().unwrap_or_default(),
            query,
            limit,
        ))
    }

    async fn list(
        &self,
        scope: &MemoryScope,
        limit: usize,
    ) -> Result<Vec<MemoryFact>, MemoryError> {
        self.recall(scope, "", limit).await
    }
}

/// 文件实现：`memory/facts.jsonl`，append + fsync。
#[derive(Debug)]
pub struct FileMemoryStore {
    path: PathBuf,
    write_lock: Mutex<()>,
}

impl FileMemoryStore {
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            path: root.into().join("memory").join("facts.jsonl"),
            write_lock: Mutex::new(()),
        }
    }

    async fn read_facts(&self) -> Result<Vec<MemoryFact>, MemoryError> {
        let scan = scan(&self.path).await?;
        Ok(scan.facts)
    }
}

#[async_trait]
impl MemoryStore for FileMemoryStore {
    async fn write(&self, draft: MemoryDraft) -> Result<MemoryFact, MemoryError> {
        validate(&draft)?;
        let _guard = self.write_lock.lock().await;
        if let Some(parent) = self.path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        let scan = scan(&self.path).await?;
        let file_len = file_len(&self.path).await?;
        if scan.valid_len < file_len {
            let raw = tokio::fs::OpenOptions::new()
                .write(true)
                .open(&self.path)
                .await?;
            raw.set_len(scan.valid_len).await?;
            raw.sync_data().await?;
        }
        let fact = MemoryFact {
            id: MemoryId::generate(),
            scope: draft.scope,
            text: draft.text.trim().to_owned(),
            provenance: draft.provenance,
            created_at_ms: draft.created_at_ms,
            tags: draft.tags,
        };
        let mut line = serde_json::to_string(&fact)
            .map_err(|error| MemoryError::Corrupt(error.to_string()))?;
        line.push('\n');
        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .await?;
        use tokio::io::AsyncWriteExt;
        file.write_all(line.as_bytes()).await?;
        file.flush().await?;
        file.sync_data().await?;
        Ok(fact)
    }

    async fn recall(
        &self,
        scope: &MemoryScope,
        query: &str,
        limit: usize,
    ) -> Result<Vec<MemoryFact>, MemoryError> {
        let _guard = self.write_lock.lock().await;
        let facts = self
            .read_facts()
            .await?
            .into_iter()
            .filter(|fact| &fact.scope == scope)
            .collect();
        Ok(rank(facts, query, limit))
    }

    async fn list(
        &self,
        scope: &MemoryScope,
        limit: usize,
    ) -> Result<Vec<MemoryFact>, MemoryError> {
        self.recall(scope, "", limit).await
    }
}

struct MemoryScan {
    facts: Vec<MemoryFact>,
    valid_len: u64,
}

async fn scan(path: &Path) -> Result<MemoryScan, MemoryError> {
    let contents = match tokio::fs::read_to_string(path).await {
        Ok(contents) => contents,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(MemoryScan {
                facts: Vec::new(),
                valid_len: 0,
            });
        }
        Err(error) => return Err(error.into()),
    };
    let mut facts = Vec::new();
    let mut valid_len = 0_u64;
    for segment in contents.split_inclusive('\n') {
        let complete = segment.ends_with('\n');
        let line = segment.strip_suffix('\n').unwrap_or(segment);
        if line.trim().is_empty() {
            valid_len = valid_len.saturating_add(segment.len() as u64);
            continue;
        }
        match serde_json::from_str::<MemoryFact>(line) {
            Ok(fact) => {
                facts.push(fact);
                valid_len = valid_len.saturating_add(segment.len() as u64);
            }
            Err(error) => {
                if complete {
                    return Err(MemoryError::Corrupt(error.to_string()));
                }
                break;
            }
        }
    }
    Ok(MemoryScan { facts, valid_len })
}

async fn file_len(path: &Path) -> Result<u64, MemoryError> {
    match tokio::fs::metadata(path).await {
        Ok(metadata) => Ok(metadata.len()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(0),
        Err(error) => Err(error.into()),
    }
}

/// 共享所有权别名。
pub type SharedMemoryStore = std::sync::Arc<dyn MemoryStore>;

#[cfg(test)]
#[path = "store_test.rs"]
mod tests;
