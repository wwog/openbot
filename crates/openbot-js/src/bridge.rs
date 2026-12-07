//! code mode 与宿主工具的同步桥。
//! 桥只接收工具名、JSON 参数与本次执行 cwd；不暴露文件/网络句柄。
//! 异步调用方应在专用阻塞线程上执行脚本，并用运行时 `block_on` 或通道实现桥。

use std::path::Path;

use serde_json::Value;

/// 工具调用桥；实现方负责 allowlist、审批与真实工具执行。
pub trait CodeModeToolBridge: Send + Sync {
    fn call_tool(&self, name: &str, arguments: Value, cwd: &Path) -> Result<Value, String>;
}

impl<F> CodeModeToolBridge for F
where
    F: Fn(&str, Value, &Path) -> Result<Value, String> + Send + Sync,
{
    fn call_tool(&self, name: &str, arguments: Value, cwd: &Path) -> Result<Value, String> {
        self(name, arguments, cwd)
    }
}
