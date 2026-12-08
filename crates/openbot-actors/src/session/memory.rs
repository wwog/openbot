//! Session 记忆策略：把 owner/project 解析成 MemoryScope，并读写记忆。
//! 只依赖 openbot-memory 与 ProjectStore；不关心模型、工具或 turn 状态机。
//! Bot owner 始终有 Bot scope；项目 scope 只在 ProjectRecord.memory_enabled 时启用。

use std::sync::Arc;

use openbot_core::{ModelRef, ProjectId, SessionId, SessionOwner, TurnId};
use openbot_memory::{
    DEFAULT_MEMORY_SUMMARY_CHARS, MemoryContext, MemoryDraft, MemoryProvenance, MemoryScope,
    SharedMemoryStore, extract_turn_candidates,
};
use openbot_model::{ContentPart, ModelItem};
use openbot_store::ProjectStore;

/// 一次会话可用的记忆来源；worker 每 turn 重新解析项目开关。
#[derive(Clone)]
pub struct SessionMemory {
    store: SharedMemoryStore,
    owner: SessionOwner,
    project_id: Option<ProjectId>,
    projects: Option<Arc<dyn ProjectStore>>,
    recall_limit: usize,
}

impl SessionMemory {
    #[must_use]
    pub fn new(
        store: SharedMemoryStore,
        owner: SessionOwner,
        project_id: Option<ProjectId>,
        projects: Option<Arc<dyn ProjectStore>>,
        recall_limit: usize,
    ) -> Self {
        Self {
            store,
            owner,
            project_id,
            projects,
            recall_limit: recall_limit.max(1),
        }
    }

    /// 当前生效的 scope；项目读取失败时降级为只有 Bot scope（如果有）。
    pub async fn scopes(&self) -> Vec<MemoryScope> {
        let mut scopes = Vec::new();
        if let SessionOwner::Bot { bot_id } = &self.owner {
            scopes.push(MemoryScope::Bot {
                bot: bot_id.clone(),
            });
        }
        if let (Some(project_id), Some(projects)) = (&self.project_id, &self.projects) {
            match projects.get_project(project_id).await {
                Ok(Some(project)) if project.memory_enabled => {
                    scopes.push(MemoryScope::Project {
                        project: project_id.clone(),
                    });
                }
                Ok(_) => {}
                Err(error) => {
                    tracing::warn!(%error, %project_id, "project memory lookup failed");
                }
            }
        }
        scopes
    }

    /// 读取本 turn 的有界 memory system 文本；没有 scope/事实时返回 None。
    pub async fn context(&self, query: &str) -> Option<String> {
        let scopes = self.scopes().await;
        if scopes.is_empty() {
            return None;
        }
        match self
            .store
            .recall_many(&scopes, query, self.recall_limit)
            .await
        {
            Ok(facts) => MemoryContext::new(&facts, DEFAULT_MEMORY_SUMMARY_CHARS).text_owned(),
            Err(error) => {
                tracing::warn!(%error, "session memory recall failed; continuing without memory");
                None
            }
        }
    }

    /// 抽取用户显式偏好并写入当前生效的 scope；失败只记录，不影响 turn。
    pub async fn remember_turn(
        &self,
        session_id: &SessionId,
        turn_id: &TurnId,
        user_text: &str,
        model: Option<ModelRef>,
        now_ms: u64,
    ) {
        let candidates = extract_turn_candidates(user_text);
        if candidates.is_empty() {
            return;
        }
        let scopes = self.scopes().await;
        for scope in scopes {
            for text in &candidates {
                let draft = MemoryDraft {
                    scope: scope.clone(),
                    text: text.clone(),
                    provenance: MemoryProvenance {
                        source: "session_turn".to_owned(),
                        conversation: None,
                        session_id: Some(session_id.clone()),
                        turn_id: Some(turn_id.clone()),
                        message_id: None,
                        bot_id: match &scope {
                            MemoryScope::Bot { bot } => Some(bot.clone()),
                            _ => None,
                        },
                        model: model.as_ref().map(|model| model.model.clone()),
                    },
                    created_at_ms: now_ms,
                    tags: Vec::new(),
                };
                if let Err(error) = self.store.write(draft).await {
                    tracing::warn!(%error, "session memory write failed");
                }
            }
        }
    }
}

/// 从历史里取最后一条用户文本；用于召回 query 与记忆抽取。
#[must_use]
pub fn last_user_text(history: &[ModelItem]) -> Option<String> {
    history.iter().rev().find_map(|item| match item {
        ModelItem::User { parts } => {
            let text = parts
                .iter()
                .filter_map(|part| match part {
                    ContentPart::Text(text) => Some(text.as_str()),
                    ContentPart::Image(_) => None,
                })
                .collect::<Vec<_>>()
                .join("\n");
            (!text.trim().is_empty()).then_some(text)
        }
        _ => None,
    })
}

#[cfg(test)]
#[path = "memory_test.rs"]
mod tests;
