//! `exec` 工具：把 Boa code mode 暴露给模型。
//! 负责参数校验、取消边界、结果渲染与输出截断；不负责审批和嵌套工具 allowlist。
//! 风险固定为 High：一次 exec 批准覆盖脚本内所有 allowlisted 工具调用。

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use openbot_core::RiskLevel;
use openbot_model::ContentPart;
use openbot_tools::tool::truncate_utf8;
use openbot_tools::{Tool, ToolContext, ToolError, ToolOutput};
use serde_json::{Value, json};

use crate::bridge::CodeModeToolBridge;
use crate::sandbox::{CodeMode, CodeModeOutcome};

pub const EXEC_TOOL_NAME: &str = "exec";
pub const DEFAULT_EXEC_TIMEOUT: Duration = Duration::from_secs(120);

/// code mode 工具。
pub struct ExecTool {
    code_mode: CodeMode,
    bridge: Arc<dyn CodeModeToolBridge>,
    timeout: Duration,
    max_output_bytes: usize,
}

impl ExecTool {
    #[must_use]
    pub fn new(code_mode: CodeMode, bridge: Arc<dyn CodeModeToolBridge>) -> Self {
        let max_output_bytes = code_mode.config().max_output_bytes;
        Self {
            code_mode,
            bridge,
            timeout: DEFAULT_EXEC_TIMEOUT,
            max_output_bytes,
        }
    }

    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }
}

#[async_trait]
impl Tool for ExecTool {
    fn name(&self) -> &str {
        EXEC_TOOL_NAME
    }

    fn description(&self) -> &str {
        "Execute JavaScript in an isolated Boa sandbox. Use tools.call(name, args) to invoke allowed tools and print/console.log for output. One approval covers every tool call inside the script."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "code": {
                    "type": "string",
                    "description": "JavaScript source. The last expression is returned as JSON; use tools.call(name, args) for host tools."
                }
            },
            "required": ["code"],
            "additionalProperties": false
        })
    }

    fn risk(&self, _args: &Value) -> RiskLevel {
        RiskLevel::High
    }

    fn timeout(&self) -> Duration {
        self.timeout
    }

    fn max_output_bytes(&self) -> usize {
        self.max_output_bytes
    }

    async fn execute(&self, ctx: ToolContext, args: Value) -> Result<ToolOutput, ToolError> {
        let code = args
            .get("code")
            .and_then(Value::as_str)
            .ok_or_else(|| ToolError::InvalidArgs("missing string field `code`".to_owned()))?;
        if ctx.cancel.is_cancelled() {
            return Err(ToolError::Cancelled);
        }

        let executed = tokio::select! {
            () = ctx.cancel.cancelled() => return Err(ToolError::Cancelled),
            result = self
                .code_mode
                .execute(code.to_owned(), self.bridge.clone(), ctx.cwd.clone()) => result,
        };
        match executed {
            Ok(outcome) => Ok(render_outcome(&outcome, self.max_output_bytes)),
            Err(error) => Ok(ToolOutput::error(format!("code mode failed: {error}"))),
        }
    }
}

/// 便捷构造函数；调用方自行注册进 `ToolRegistry`。
#[must_use]
pub fn exec_tool(code_mode: CodeMode, bridge: Arc<dyn CodeModeToolBridge>) -> Arc<dyn Tool> {
    Arc::new(ExecTool::new(code_mode, bridge))
}

fn render_outcome(outcome: &CodeModeOutcome, max_output_bytes: usize) -> ToolOutput {
    let mut text = outcome.output.clone();
    if outcome.value != Value::Null {
        let rendered = match &outcome.value {
            Value::String(text) => text.clone(),
            other => serde_json::to_string_pretty(other).unwrap_or_else(|_| other.to_string()),
        };
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        if !text.is_empty() {
            text.push_str("Result:\n");
        }
        text.push_str(&rendered);
    }
    if text.trim().is_empty() {
        text = "(no output)".to_owned();
    }
    let (text, truncated) = truncate_utf8(&text, max_output_bytes);
    ToolOutput {
        parts: vec![ContentPart::Text(text)],
        is_error: false,
        truncated: truncated || outcome.output_truncated,
    }
}

#[cfg(test)]
#[path = "exec_tool_test.rs"]
mod tests;
