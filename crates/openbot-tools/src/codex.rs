//! codex 默认工具集：名称、顺序与默认注册集合。
//! 只负责注册；具体实现分别在 exec_command/apply_patch/plan/... 模块。
//! `shell` 不在默认集合中，避免模型同时看到两套命令工具。

use std::sync::Arc;

use crate::apply_patch::ApplyPatchTool;
use crate::exec_command::{ExecCommandTool, WriteStdinTool};
use crate::multi_agent::{CloseAgentTool, SendInputTool, SpawnAgentTool, WaitAgentTool};
use crate::permissions::RequestPermissionsTool;
use crate::plan::UpdatePlanTool;
use crate::registry::ToolRegistry;
use crate::tool::ToolError;
use crate::user_input::RequestUserInputTool;
use crate::view_image::ViewImageTool;

/// 默认暴露给模型的工具；顺序用于文档与 allowlist 生成，实际 schema 按名称排序。
pub const CODEX_DEFAULT_TOOLS: &[&str] = &[
    "exec_command",
    "write_stdin",
    "apply_patch",
    "update_plan",
    "view_image",
    "spawn_agent",
    "send_input",
    "wait_agent",
    "close_agent",
    "request_user_input",
    "request_permissions",
];

/// 注册 codex 默认工具；重名按 ToolRegistry 规则显式失败。
pub fn register_codex_tools(registry: &mut ToolRegistry) -> Result<(), ToolError> {
    registry.register(Arc::new(ExecCommandTool::new()))?;
    registry.register(Arc::new(WriteStdinTool))?;
    registry.register(Arc::new(ApplyPatchTool::new()))?;
    registry.register(Arc::new(UpdatePlanTool))?;
    registry.register(Arc::new(ViewImageTool))?;
    registry.register(Arc::new(SpawnAgentTool))?;
    registry.register(Arc::new(SendInputTool))?;
    registry.register(Arc::new(WaitAgentTool))?;
    registry.register(Arc::new(CloseAgentTool))?;
    registry.register(Arc::new(RequestUserInputTool))?;
    registry.register(Arc::new(RequestPermissionsTool))?;
    Ok(())
}

/// 独立 registry；组合根没有额外工具时直接用。
pub fn codex_default_registry() -> Result<ToolRegistry, ToolError> {
    let mut registry = ToolRegistry::new();
    register_codex_tools(&mut registry)?;
    Ok(registry)
}

#[cfg(test)]
#[path = "codex_test.rs"]
mod tests;
