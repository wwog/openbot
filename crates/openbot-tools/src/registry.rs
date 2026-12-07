//! ToolRegistry：名称索引、策略过滤、超时/取消/panic 边界。
//! 负责把工具故障隔离成 ToolError；不负责审批和模型循环。
//! 注册顺序不影响模型看到的 schema：定义按名称排序，保证 prompt 稳定。

use std::collections::HashMap;
use std::sync::Arc;

use openbot_core::ToolPolicy;
use openbot_model::ToolDefinition;
use serde_json::Value;

use crate::tool::{Tool, ToolContext, ToolError, ToolOutput, enforce_output_budget};

/// 工具注册表；克隆 Arc 后跨 session 共享。
#[derive(Default)]
pub struct ToolRegistry {
    tools: HashMap<String, Arc<dyn Tool>>,
}

impl std::fmt::Debug for ToolRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ToolRegistry")
            .field("tools", &self.tools.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl ToolRegistry {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 注册工具；重名必须显式失败，不能靠后注册覆盖。
    pub fn register(&mut self, tool: Arc<dyn Tool>) -> Result<(), ToolError> {
        let name = tool.name().to_owned();
        if name.trim().is_empty() {
            return Err(ToolError::InvalidArgs("tool name must be non-empty".into()));
        }
        if self.tools.contains_key(&name) {
            return Err(ToolError::InvalidArgs(format!(
                "tool {name} is already registered"
            )));
        }
        self.tools.insert(name, tool);
        Ok(())
    }

    #[must_use]
    pub fn get(&self, name: &str) -> Option<Arc<dyn Tool>> {
        self.tools.get(name).cloned()
    }

    #[must_use]
    pub fn contains(&self, name: &str) -> bool {
        self.tools.contains_key(name)
    }

    /// 按策略过滤后发给模型的工具定义；排序保证 golden/prompt cache 稳定。
    #[must_use]
    pub fn definitions(&self, policy: &ToolPolicy) -> Vec<ToolDefinition> {
        let mut definitions = self
            .tools
            .iter()
            .filter(|(name, _)| policy.allows(name))
            .map(|(_, tool)| tool.definition())
            .collect::<Vec<_>>();
        definitions.sort_by(|a, b| definition_name(a).cmp(definition_name(b)));
        definitions
    }

    /// 执行工具；超时、取消、panic 都在这里收敛，worker 不需要自己处理。
    pub async fn execute(
        &self,
        name: &str,
        ctx: ToolContext,
        args: Value,
    ) -> Result<ToolOutput, ToolError> {
        let tool = self
            .get(name)
            .ok_or_else(|| ToolError::Unavailable(format!("unknown tool {name}")))?;
        let cancel = ctx.cancel.clone();
        let limit = tool.timeout();
        let max_output_bytes = tool.max_output_bytes();
        let mut handle = tokio::spawn(async move { tool.execute(ctx, args).await });
        tokio::select! {
            biased;
            () = cancel.cancelled() => {
                handle.abort();
                Err(ToolError::Cancelled)
            }
            result = tokio::time::timeout(limit, &mut handle) => {
                match result {
                    Err(_) => {
                        handle.abort();
                        Err(ToolError::Timeout)
                    }
                    Ok(Ok(result)) => result.map(|mut output| {
                        enforce_output_budget(&mut output, max_output_bytes);
                        output
                    }),
                    Ok(Err(join_error)) => Err(ToolError::Panic(join_error.to_string())),
                }
            }
        }
    }
}

fn definition_name(definition: &ToolDefinition) -> &str {
    match definition {
        ToolDefinition::Function { name, .. }
        | ToolDefinition::Freeform { name, .. }
        | ToolDefinition::Namespace { name, .. } => name,
    }
}

#[cfg(test)]
#[path = "registry_test.rs"]
mod tests;
