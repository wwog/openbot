//! MemoryStore 端口与内存/文件实现。
//! provenance 必须由调用方提供；recall 不跨 scope，多 scope 查询由 `recall_many` 合并。
//! 文件实现按 scope 分目录，append-only 事实 + 可读摘要；尾部半条丢弃。
//! 不导入 Session/Agent/Provider 逻辑，只接受 id 与文本。

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use async_trait::async_trait;
use openbot_core::{
    AgentRef, BotId, ClientMsgId, ConversationId, MemoryId, ProjectId, SessionId, TurnId,
};
use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

use crate::context::{DEFAULT_MEMORY_SUMMARY_CHARS, render_memory_text};

/// 记忆作用域；查询只命中同一 scope。
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MemoryScope {
    Global,
    Agent {
        agent: AgentRef,
    },
    Bot {
        bot: BotId,
    },
    /// 项目级记忆；只有项目显式开启后才会被召回/写入。
    Project {
        project: ProjectId,
    },
    Conversation {
        conversation: ConversationId,
    },
}

impl MemoryScope {
    /// 文件实现的作用域目录；稳定、可读，且只允许安全字符。
    #[must_use]
    pub fn storage_key(&self) -> String {
        match self {
            Self::Global => "global".to_owned(),
            Self::Agent { agent } => {
                format!(
                    "agents/{}/v{}",
                    safe_component(agent.id.as_str()),
                    agent.version
                )
            }
            Self::Bot { bot } => format!("bots/{}", safe_component(bot.as_str())),
            Self::Project { project } => format!("projects/{}", safe_component(project.as_str())),
            Self::Conversation { conversation } => {
                format!("conversations/{}", safe_component(conversation.as_str()))
            }
        }
    }
}

fn safe_component(value: &str) -> String {
    let sanitized = value
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
                ch
            } else {
                '_'
            }
        })
        .collect::<String>();
    if sanitized.is_empty() {
        "_".to_owned()
    } else {
        sanitized
    }
}

/// 记忆来源；审计/删除/回放都靠它。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryProvenance {
    pub source: String,
    #[serde(default)]
    pub conversation: Option<ConversationId>,
    #[serde(default)]
    pub session_id: Option<SessionId>,
    #[serde(default)]
    pub turn_id: Option<TurnId>,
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
            session_id: None,
            turn_id: None,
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
    #[error("memory scope is not enabled")]
    ScopeDisabled,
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

    /// 多 scope 合并召回；用于 Bot/Project 同时命中时只注入一份有上限的上下文。
    async fn recall_many(
        &self,
        scopes: &[MemoryScope],
        query: &str,
        limit: usize,
    ) -> Result<Vec<MemoryFact>, MemoryError> {
        let mut facts = Vec::new();
        for scope in scopes {
            facts.extend(self.recall(scope, query, limit).await?);
        }
        Ok(rank(facts, query, limit))
    }
}

const MAX_TEXT_CHARS: usize = 16_384;
const MAX_MEMORY_MARKDOWN_CHARS: usize = 262_144;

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
    // 同一句话可能同时写进 Bot 与 Project scope；合并召回只能注入一份，
    // 否则重复事实会吃掉预算，并让模型误以为出现频率更高。排序后保留得分最高的一条。
    let mut seen = HashSet::new();
    facts.retain(|fact| seen.insert(fact.text.clone()));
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
        let text = draft.text.trim().to_owned();
        let mut facts = self.facts.write().await;
        let scope_facts = facts.entry(draft.scope.clone()).or_default();
        if let Some(existing) = scope_facts.iter().find(|fact| fact.text == text) {
            return Ok(existing.clone());
        }
        let fact = MemoryFact {
            id: MemoryId::generate(),
            scope: draft.scope,
            text,
            provenance: draft.provenance,
            created_at_ms: draft.created_at_ms,
            tags: draft.tags,
        };
        scope_facts.push(fact.clone());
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

/// 文件实现：每个 scope 独立目录，Codex 式 `MEMORY.md` + `memory_summary.md` + `facts.jsonl`。
///
/// - `facts.jsonl` 是唯一的事实写入点；append + fsync，尾部半条在下次写入前截断。
/// - `MEMORY.md` 是全量可读索引，`memory_summary.md` 是有界可读摘要。
/// - 写入事实后同步刷新摘要；摘要只用于阅读，不作为召回真相源。
/// - 读用共享锁、写用独占锁：后台记忆写入不会阻塞同一 turn 的召回。
#[derive(Debug)]
pub struct FileMemoryStore {
    root: PathBuf,
    write_lock: RwLock<()>,
}

impl FileMemoryStore {
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            write_lock: RwLock::new(()),
        }
    }

    fn scope_dir(&self, scope: &MemoryScope) -> PathBuf {
        self.root.join("memory").join(scope.storage_key())
    }

    fn facts_path(&self, scope: &MemoryScope) -> PathBuf {
        self.scope_dir(scope).join("facts.jsonl")
    }

    async fn read_scope_facts(&self, scope: &MemoryScope) -> Result<Vec<MemoryFact>, MemoryError> {
        Ok(scan(&self.facts_path(scope)).await?.facts)
    }
}

#[async_trait]
impl MemoryStore for FileMemoryStore {
    async fn write(&self, draft: MemoryDraft) -> Result<MemoryFact, MemoryError> {
        validate(&draft)?;
        let _guard = self.write_lock.write().await;
        let dir = self.scope_dir(&draft.scope);
        tokio::fs::create_dir_all(&dir).await?;
        let path = dir.join("facts.jsonl");
        let scan = scan(&path).await?;
        let text = draft.text.trim().to_owned();
        if let Some(existing) = scan.facts.iter().find(|fact| fact.text == text) {
            return Ok(existing.clone());
        }
        let file_len = file_len(&path).await?;
        if scan.valid_len < file_len {
            let raw = tokio::fs::OpenOptions::new()
                .write(true)
                .open(&path)
                .await?;
            raw.set_len(scan.valid_len).await?;
            raw.sync_data().await?;
        }
        let fact = MemoryFact {
            id: MemoryId::generate(),
            scope: draft.scope.clone(),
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
            .open(&path)
            .await?;
        use tokio::io::AsyncWriteExt;
        if scan.valid_len > 0 && !scan.valid_ends_with_newline {
            file.write_all(b"\n").await?;
        }
        file.write_all(line.as_bytes()).await?;
        file.flush().await?;
        file.sync_data().await?;

        let mut facts = scan.facts;
        facts.push(fact.clone());
        self.rewrite_summaries(&dir, &facts).await?;
        Ok(fact)
    }

    async fn recall(
        &self,
        scope: &MemoryScope,
        query: &str,
        limit: usize,
    ) -> Result<Vec<MemoryFact>, MemoryError> {
        let _guard = self.write_lock.read().await;
        Ok(rank(self.read_scope_facts(scope).await?, query, limit))
    }

    async fn list(
        &self,
        scope: &MemoryScope,
        limit: usize,
    ) -> Result<Vec<MemoryFact>, MemoryError> {
        self.recall(scope, "", limit).await
    }
}

impl FileMemoryStore {
    async fn rewrite_summaries(&self, dir: &Path, facts: &[MemoryFact]) -> Result<(), MemoryError> {
        let memory_md = render_fact_index(facts);
        let memory_md = truncate_chars(&memory_md, MAX_MEMORY_MARKDOWN_CHARS);
        write_atomic(&dir.join("MEMORY.md"), memory_md.as_bytes()).await?;
        if let Some(summary) = render_memory_text(facts, DEFAULT_MEMORY_SUMMARY_CHARS) {
            write_atomic(&dir.join("memory_summary.md"), summary.as_bytes()).await?;
        } else {
            write_atomic(&dir.join("memory_summary.md"), b"").await?;
        }
        Ok(())
    }
}

fn render_fact_index(facts: &[MemoryFact]) -> String {
    let mut text = String::from("# Memory\n\n");
    let mut ordered = facts.to_vec();
    ordered.sort_by(|a, b| {
        a.created_at_ms
            .cmp(&b.created_at_ms)
            .then_with(|| a.id.cmp(&b.id))
    });
    for fact in ordered {
        text.push_str(&format!(
            "- {} — {} (source: {})\n",
            fact.id,
            fact.text.replace('\n', " "),
            fact.provenance.source
        ));
    }
    text
}

fn truncate_chars(value: &str, max: usize) -> String {
    value.chars().take(max).collect()
}

async fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), MemoryError> {
    let tmp = path.with_extension(format!("{}.tmp", MemoryId::generate()));
    tokio::fs::write(&tmp, bytes).await?;
    tokio::fs::rename(&tmp, path).await?;
    Ok(())
}

struct MemoryScan {
    facts: Vec<MemoryFact>,
    valid_len: u64,
    valid_ends_with_newline: bool,
}

async fn scan(path: &Path) -> Result<MemoryScan, MemoryError> {
    let contents = match tokio::fs::read_to_string(path).await {
        Ok(contents) => contents,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(MemoryScan {
                facts: Vec::new(),
                valid_len: 0,
                valid_ends_with_newline: true,
            });
        }
        Err(error) => return Err(error.into()),
    };
    let mut facts = Vec::new();
    let mut valid_len = 0_u64;
    let mut valid_ends_with_newline = true;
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
                valid_ends_with_newline = complete;
            }
            Err(error) => {
                if complete {
                    return Err(MemoryError::Corrupt(error.to_string()));
                }
                break;
            }
        }
    }
    Ok(MemoryScan {
        facts,
        valid_len,
        valid_ends_with_newline,
    })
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
