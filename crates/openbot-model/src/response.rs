//! 模型终态响应：输出 item、stop 细节、usage 与指标。
//! 这里是 Completed 的唯一权威；流式 delta 只用于展示。
//! 不包含输入侧 item，避免与调用方保存的会话重复。

use serde::{Deserialize, Serialize};

use crate::conversation::{ModelItem, ProviderState};

/// 模型停止原因。provider 的原始字符串另存，不丢。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    EndTurn,
    ToolUse,
    MaxTokens,
    StopSequence,
    ContentFilter,
    Pause,
    Unknown,
}

/// 归一化 token 用量；provider 未报告时为 None。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelUsage {
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub total_tokens: u32,
    pub reasoning_tokens: u32,
    pub cached_prompt_tokens: u32,
    pub cache_creation_prompt_tokens: u32,
}

/// 协议层可观测指标。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelMetrics {
    pub ttft_ms: Option<u64>,
    pub ttlb_ms: Option<u64>,
    pub chunk_count: u64,
}

/// 一次模型请求的终态响应。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModelResponse {
    pub items: Vec<ModelItem>,
    pub stop: StopReason,
    pub stop_message: Option<String>,
    pub raw_stop_reason: Option<String>,
    pub stop_sequence: Option<String>,
    pub message_id: Option<String>,
    pub usage: Option<ModelUsage>,
    pub cost_usd_ticks: Option<i64>,
    pub metrics: ModelMetrics,
    pub provider_state: Option<ProviderState>,
}

impl ModelResponse {
    /// 输出侧 assistant 文本；用于 UI/日志的便捷读取。
    #[must_use]
    pub fn assistant_text(&self) -> String {
        self.items
            .iter()
            .filter_map(|item| match item {
                ModelItem::Assistant { content, .. } => Some(content.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("")
    }

    /// 输出侧工具调用。
    #[must_use]
    pub fn tool_calls(&self) -> Vec<&crate::conversation::ModelToolCall> {
        self.items
            .iter()
            .flat_map(|item| match item {
                ModelItem::Assistant { tool_calls, .. } => tool_calls.iter().collect::<Vec<_>>(),
                _ => Vec::new(),
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "response_test.rs"]
mod tests;
