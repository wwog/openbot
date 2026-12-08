//! exec_command 的结果 JSON：退出码、输出、截断与沙箱拒绝提示。
//! 只做映射；不执行进程、不做审批。
//! `sandbox_denied` 是提示字段，模型仍能读到原始 stderr。

use serde_json::json;

use crate::tool::ToolOutput;

use super::{DEFAULT_YIELD_MS, MAX_YIELD_MS, MIN_YIELD_MS};

const DEFAULT_MAX_OUTPUT_TOKENS: u64 = 10_000;

pub(super) fn render_result(result: RunResult) -> ToolOutput {
    let mut value = json!({
        "wall_time_seconds": result.wall_time_seconds,
        "output": result.output,
    });
    if let Some(exit_code) = result.exit_code {
        value["exit_code"] = json!(exit_code);
    }
    if let Some(session_id) = result.session_id {
        value["session_id"] = json!(session_id);
    }
    if result.truncated {
        value["original_token_count"] = json!(result.original_token_count);
        value["truncated"] = json!(true);
    }
    if let Some(denial) =
        openbot_core::detect_denial(result.backend, &result.output, result.exit_code)
    {
        // 只增加提示字段；模型/UI 仍需看原始 stderr。
        value["sandbox_denied"] = json!(format!("{denial:?}").to_ascii_lowercase());
        value["sandbox_backend"] = json!(result.backend.as_str());
    }
    ToolOutput {
        parts: vec![openbot_model::ContentPart::Text(value.to_string())],
        is_error: !result.success,
        truncated: result.truncated,
    }
}

pub(super) struct RunResult {
    pub(super) output: String,
    pub(super) truncated: bool,
    pub(super) exit_code: Option<i32>,
    pub(super) success: bool,
    pub(super) session_id: Option<u64>,
    pub(super) wall_time_seconds: f64,
    pub(super) original_token_count: Option<u64>,
    pub(super) backend: openbot_core::SandboxType,
}

pub(super) fn clamp_yield(value: Option<u64>) -> u64 {
    value
        .unwrap_or(DEFAULT_YIELD_MS)
        .clamp(MIN_YIELD_MS, MAX_YIELD_MS)
}

pub(super) fn token_budget(value: Option<u64>) -> usize {
    let tokens = value
        .filter(|value| *value > 0)
        .unwrap_or(DEFAULT_MAX_OUTPUT_TOKENS);
    usize::try_from(tokens.saturating_mul(4).min(1_000_000)).unwrap_or(1_000_000)
}
