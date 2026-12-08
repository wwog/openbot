//! 上下文组装：system 前缀 + 历史，超预算时按 user 分组丢最旧。
//! 稳定前缀优先（prompt cache）；不拆 tool call/result 对，不裁最后一条 user。
//! token 数用字符估算，真实 tokenizer 在 M2 接入；这里只做保守预算。

use openbot_core::AgentSpec;
use openbot_model::{ContentPart, ModelItem};
use openbot_skills::{DEFAULT_INDEX_BUDGET_CHARS, SkillIndex};
use sha2::{Digest, Sha256};

/// 组装结果；prompt_hash 进 ContextAssembled 事件。
#[derive(Clone, Debug, PartialEq)]
pub struct BuiltContext {
    pub items: Vec<ModelItem>,
    pub token_count: u64,
    pub prompt_hash: String,
    pub trimmed: bool,
}

/// 组装器；预算按模型能力固定。
#[derive(Clone, Copy, Debug)]
pub struct ContextBuilder {
    pub max_context_tokens: u64,
    pub output_reserve: u64,
    pub tool_schema_reserve: u64,
}

impl ContextBuilder {
    #[must_use]
    pub fn new(max_context_tokens: u64, max_output_tokens: u32) -> Self {
        Self {
            max_context_tokens,
            output_reserve: u64::from(max_output_tokens),
            tool_schema_reserve: 1_000,
        }
    }

    /// 历史已包含当前 user input；这里只追加 system 前缀并裁剪。
    ///
    /// 记忆作为最后一个 system 槽位（架构 §8.6 第 5 项）。超预算时先裁最旧的
    /// user 组，仍超出再整体丢弃记忆；这样不会为了保留记忆而拆散最近的 tool 往返。
    #[must_use]
    pub fn build(
        &self,
        spec: &AgentSpec,
        skills: &SkillIndex,
        history: &[ModelItem],
        memory: Option<&str>,
    ) -> BuiltContext {
        let mut system = spec
            .prompt
            .system
            .iter()
            .filter(|text| !text.trim().is_empty())
            .map(|text| ModelItem::system(text.clone()))
            .collect::<Vec<_>>();
        if let Some(project) = &spec.prompt.project_instructions
            && !project.trim().is_empty()
        {
            system.push(ModelItem::system(format!(
                "Project instructions:\n{project}"
            )));
        }
        let skills_budget = if spec.skills.max_index_chars == 0 {
            DEFAULT_INDEX_BUDGET_CHARS
        } else {
            spec.skills.max_index_chars
        };
        let skills_index = skills.render_index(skills_budget);
        if !skills_index.trim().is_empty() {
            system.push(ModelItem::system(skills_index));
        }
        let memory_item = memory
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(|text| ModelItem::system(text.to_owned()));
        if let Some(item) = &memory_item {
            system.push(item.clone());
        }

        let budget = self
            .max_context_tokens
            .saturating_sub(self.output_reserve)
            .saturating_sub(self.tool_schema_reserve)
            .max(1);
        let has_memory = memory_item.is_some();
        let mut system_tokens = system.iter().map(estimate_item_tokens).sum::<u64>();
        let mut groups = group_by_user(history);
        let mut trimmed = false;
        let mut history_tokens = groups
            .iter()
            .flat_map(|group| group.iter())
            .map(estimate_item_tokens)
            .sum::<u64>();
        // 架构 §8.6：超预算先压缩/裁旧 turn，再裁 memory，最后保留最近输入。
        while system_tokens + history_tokens > budget && groups.len() > 1 {
            let removed = groups.remove(0);
            history_tokens -= removed.iter().map(estimate_item_tokens).sum::<u64>();
            trimmed = true;
        }
        if system_tokens + history_tokens > budget && has_memory {
            system.pop();
            trimmed = true;
            system_tokens = system.iter().map(estimate_item_tokens).sum::<u64>();
        }

        let mut items = system;
        let mut token_count = system_tokens;
        for item in groups.into_iter().flatten() {
            token_count += estimate_item_tokens(&item);
            items.push(item);
        }
        let prompt_hash = hash_items(&items);
        BuiltContext {
            items,
            token_count,
            prompt_hash,
            trimmed,
        }
    }
}

/// 每个 User 开启一组；assistant/tool result 跟随其 user。
fn group_by_user(history: &[ModelItem]) -> Vec<Vec<ModelItem>> {
    let mut groups: Vec<Vec<ModelItem>> = Vec::new();
    let mut current: Vec<ModelItem> = Vec::new();
    for item in history {
        if matches!(item, ModelItem::User { .. }) && !current.is_empty() {
            groups.push(std::mem::take(&mut current));
        }
        current.push(item.clone());
    }
    if !current.is_empty() {
        groups.push(current);
    }
    groups
}

fn estimate_item_tokens(item: &ModelItem) -> u64 {
    let text_chars = match item {
        ModelItem::System { text } | ModelItem::Reasoning { text, .. } => text.chars().count(),
        ModelItem::User { parts } | ModelItem::ToolResult { parts, .. } => parts
            .iter()
            .map(|part| match part {
                ContentPart::Text(text) => text.chars().count(),
                ContentPart::Image(_) => 0,
            })
            .sum(),
        ModelItem::Assistant {
            content,
            tool_calls,
            ..
        } => {
            content.chars().count()
                + tool_calls
                    .iter()
                    .map(|call| call.name.chars().count() + call.arguments.chars().count())
                    .sum::<usize>()
        }
        ModelItem::BackendToolCall { provider_state } => {
            provider_state.payload.to_string().chars().count()
        }
    };
    let images = match item {
        ModelItem::User { parts } | ModelItem::ToolResult { parts, .. } => parts
            .iter()
            .filter(|part| matches!(part, ContentPart::Image(_)))
            .count()
            as u64,
        _ => 0,
    };
    // 4 chars ≈ 1 token 的保守估算 + 每条消息固定开销 + 图片固定预算。
    u64::try_from(text_chars).unwrap_or(u64::MAX) / 4 + 8 + images * 1_000
}

fn hash_items(items: &[ModelItem]) -> String {
    let bytes = serde_json::to_vec(items).unwrap_or_default();
    let digest = Sha256::digest(bytes);
    digest
        .iter()
        .fold(String::with_capacity(64), |mut out, byte| {
            use std::fmt::Write as _;
            let _ = write!(out, "{byte:02x}");
            out
        })
}

#[cfg(test)]
#[path = "context_test.rs"]
mod tests;
