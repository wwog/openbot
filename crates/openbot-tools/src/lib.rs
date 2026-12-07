//! 工具端口与内置工具。
//! 负责 schema、风险、执行、超时与输出截断；不负责审批等待（actors 负责）。

pub mod apply_patch;
pub mod patch_parser;
pub mod registry;
pub mod shell;
pub mod tool;

pub use apply_patch::ApplyPatchTool;
pub use registry::ToolRegistry;
pub use shell::ShellTool;
pub use tool::{Tool, ToolContext, ToolError, ToolOutput};
