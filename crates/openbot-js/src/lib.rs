//! openbot-js：Boa code mode 沙箱。
//! 负责 VM/循环/递归/工具/输出预算与 `tools.call` 桥接；不负责工具审批或真实执行。
//! 脚本默认没有文件/网络/进程能力；唯一宿主入口是同步工具桥。

mod bridge;
mod config;
mod error;
mod exec_tool;
mod registry_bridge;
pub mod sandbox;

pub use bridge::CodeModeToolBridge;
pub use config::CodeModeConfig;
pub use error::CodeModeError;
pub use exec_tool::{DEFAULT_EXEC_TIMEOUT, EXEC_TOOL_NAME, ExecTool, exec_tool};
pub use registry_bridge::ToolRegistryBridge;
pub use sandbox::{CodeMode, CodeModeOutcome};
