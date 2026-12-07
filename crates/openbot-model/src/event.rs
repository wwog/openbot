//! 模型流事件：Started → deltas → Completed/Failed。
//! 终态恰好一次；Completed.response.items 是权威，delta 只用于展示。
//! 事件不包含密钥；provider 原始诊断放 Diagnostic。

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::ModelError;
use crate::response::ModelResponse;

/// 内容通道。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeltaChannel {
    Text,
    Reasoning,
    Narration,
}

/// 诊断类别；不属于会话内容。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticKind {
    Metadata,
    Degraded,
    ImagesStripped,
    DoomLoop,
    Lagged,
    ReasoningSignature,
    Other,
}

/// 模型流事件。
#[derive(Clone, Debug, PartialEq)]
pub enum ModelEvent {
    Started {
        request_id: String,
        model: String,
    },
    ResponseStarted {
        message_id: Option<String>,
        model: Option<String>,
        input_tokens: Option<u64>,
    },
    Delta {
        item_index: u32,
        part_index: u32,
        channel: DeltaChannel,
        text: String,
    },
    ToolCallDelta {
        tool_index: u32,
        id: Option<String>,
        name: Option<String>,
        arguments_delta: Option<String>,
    },
    BackendToolCallStarted {
        call_id: String,
        name: String,
    },
    BackendToolCallCompleted {
        call_id: String,
        name: String,
        result: Option<Value>,
    },
    Completed {
        response: Box<ModelResponse>,
    },
    Failed {
        error: ModelError,
    },
    Diagnostic {
        kind: DiagnosticKind,
        payload: Value,
    },
}
