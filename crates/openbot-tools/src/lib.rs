//! 工具端口与内置工具。
//! 负责 schema、风险、执行、超时与输出截断；不负责审批等待（actors 负责）。
//! codex 默认工具集见 [`codex_default_registry`]；`shell` 仅保留兼容旧配置。

pub mod apply_patch;
pub mod codex;
pub mod command_safety;
pub mod exec_command;
mod exec_policy;
mod exec_session;
mod head_tail;
pub mod host;
pub mod multi_agent;
mod net_proxy;
mod patch_io;
pub mod patch_parser;
pub mod permissions;
pub mod plan;
mod pty;
pub mod registry;
pub mod security;
mod seek_sequence;
pub mod shell;
mod text_file;
pub mod tool;
pub mod user_input;
pub mod view_image;

pub use apply_patch::ApplyPatchTool;
pub use codex::{CODEX_DEFAULT_TOOLS, codex_default_registry, register_codex_tools};
pub use exec_command::{ExecCommandTool, WriteStdinTool};
pub use host::{
    AgentStatusInfo, ForkTurns, PermissionsGrant, PlanUpdate, SpawnAgentRequest, SpawnedAgent,
    ToolHost, UserInputRequest, UserInputResponse, WaitAgentResult, host_unavailable,
};
pub use multi_agent::{CloseAgentTool, SendInputTool, SpawnAgentTool, WaitAgentTool};
pub use permissions::RequestPermissionsTool;
pub use plan::UpdatePlanTool;
pub use registry::ToolRegistry;
pub use shell::ShellTool;
pub use tool::{Tool, ToolContext, ToolError, ToolOutput};
pub use user_input::RequestUserInputTool;
pub use view_image::ViewImageTool;
