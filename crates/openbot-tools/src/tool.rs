//! Tool 契约：schema、风险、执行、超时、输出上限。
//! 工具失败分两类：模型可见错误走 `Ok(is_error=true)`；派发/超时/panic 走 Err。
//! 不负责审批等待和并发调度；registry/worker 负责。

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use openbot_core::{RiskLevel, SecurityProfile};
use openbot_model::{ContentPart, ToolDefinition};
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::host::ToolHost;

/// 执行上下文；cwd 已由 session/spec 固定。
/// `security` 是本次调用的沙箱/网络画像；`host` 只在 actor 接线后可用（子代理、用户输入）。
#[derive(Clone)]
pub struct ToolContext {
    pub cwd: PathBuf,
    pub cancel: CancellationToken,
    pub security: SecurityProfile,
    pub host: Option<Arc<dyn ToolHost>>,
    /// 当前会话的嵌套深度；根会话为 0。
    pub depth: u32,
    /// AgentSpec 允许的最大嵌套深度；子代理工具在本地先拒绝超限。
    pub max_spawn_depth: u32,
    /// 进程会话命名空间；exec_command 的 session_id 只在同一 scope 内可续接。
    pub scope: String,
}

impl std::fmt::Debug for ToolContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ToolContext")
            .field("cwd", &self.cwd)
            .field("security", &self.security)
            .field("host", &self.host.is_some())
            .field("depth", &self.depth)
            .finish()
    }
}

impl ToolContext {
    #[must_use]
    pub fn new(cwd: impl Into<PathBuf>) -> Self {
        Self {
            cwd: cwd.into(),
            cancel: CancellationToken::new(),
            security: SecurityProfile::default(),
            host: None,
            depth: 0,
            max_spawn_depth: 1,
            scope: "default".to_owned(),
        }
    }

    #[must_use]
    pub fn with_scope(mut self, scope: impl Into<String>) -> Self {
        self.scope = scope.into();
        self
    }

    #[must_use]
    pub fn with_security(mut self, security: SecurityProfile) -> Self {
        self.security = security;
        self
    }

    #[must_use]
    pub fn with_host(mut self, host: Arc<dyn ToolHost>) -> Self {
        self.host = Some(host);
        self
    }

    #[must_use]
    pub fn with_depth(mut self, depth: u32) -> Self {
        self.depth = depth;
        self
    }

    #[must_use]
    pub fn with_max_spawn_depth(mut self, max_spawn_depth: u32) -> Self {
        self.max_spawn_depth = max_spawn_depth;
        self
    }
}

/// 工具输出；大输出必须截断并标记。
#[derive(Clone, Debug, PartialEq)]
pub struct ToolOutput {
    pub parts: Vec<ContentPart>,
    pub is_error: bool,
    pub truncated: bool,
}

impl ToolOutput {
    #[must_use]
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            parts: vec![ContentPart::Text(text.into())],
            is_error: false,
            truncated: false,
        }
    }

    #[must_use]
    pub fn error(text: impl Into<String>) -> Self {
        Self {
            parts: vec![ContentPart::Text(text.into())],
            is_error: true,
            truncated: false,
        }
    }

    #[must_use]
    pub fn text_content(&self) -> String {
        self.parts
            .iter()
            .filter_map(|part| match part {
                ContentPart::Text(text) => Some(text.as_str()),
                ContentPart::Image(_) => None,
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// 工具执行错误；只有模型看不到的调度/宿主故障才用 Err。
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ToolError {
    #[error("invalid arguments: {0}")]
    InvalidArgs(String),
    #[error("tool timed out")]
    Timeout,
    #[error("tool was cancelled")]
    Cancelled,
    #[error("tool panicked: {0}")]
    Panic(String),
    #[error("tool is unavailable: {0}")]
    Unavailable(String),
    #[error("internal tool error: {0}")]
    Internal(String),
}

/// 工具端口。
#[async_trait]
pub trait Tool: Send + Sync {
    fn name(&self) -> &str;

    fn description(&self) -> &str;

    /// JSON Schema object。
    fn parameters(&self) -> Value;

    /// 风险按具体参数变化；默认中等，写操作工具必须覆盖。
    fn risk(&self, _args: &Value) -> RiskLevel {
        RiskLevel::Medium
    }

    fn timeout(&self) -> Duration {
        Duration::from_secs(60)
    }

    fn max_output_bytes(&self) -> usize {
        64 * 1024
    }

    /// 发给模型的工具定义；默认 JSON function。
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::Function {
            name: self.name().to_owned(),
            description: Some(self.description().to_owned()),
            parameters: self.parameters(),
        }
    }

    async fn execute(&self, ctx: ToolContext, args: Value) -> Result<ToolOutput, ToolError>;
}

/// 按工具声明的 `max_output_bytes` 截断文本部分；图片不受文本预算影响。
/// registry 统一调用，避免每个工具各自实现一套上限。
pub fn enforce_output_budget(output: &mut ToolOutput, max_bytes: usize) {
    let mut remaining = max_bytes;
    let mut parts = Vec::with_capacity(output.parts.len());
    for part in std::mem::take(&mut output.parts) {
        match part {
            ContentPart::Text(text) => {
                if remaining == 0 {
                    output.truncated = true;
                    continue;
                }
                let (text, cut) = truncate_utf8(&text, remaining);
                output.truncated |= cut;
                remaining = remaining.saturating_sub(text.len());
                if !text.is_empty() {
                    parts.push(ContentPart::Text(text));
                }
            }
            image => parts.push(image),
        }
    }
    output.parts = parts;
}

/// 按 UTF-8 边界截断，避免把多字节字符劈开。
#[must_use]
pub fn truncate_utf8(text: &str, max_bytes: usize) -> (String, bool) {
    if text.len() <= max_bytes {
        return (text.to_owned(), false);
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    (text[..end].to_owned(), true)
}

/// 把 stdout/stderr 合并成模型可见文本；任一截断都标记。
#[must_use]
pub fn combine_output(stdout: &str, stderr: &str, max_bytes: usize) -> (String, bool) {
    let mut text = String::new();
    text.push_str(stdout);
    if !stderr.trim().is_empty() {
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str("[stderr]\n");
        text.push_str(stderr);
    }
    truncate_utf8(&text, max_bytes)
}

#[cfg(test)]
#[path = "tool_test.rs"]
mod tests;
