//! ToolRegistry → code mode 同步桥。
//! 负责把 `tools.call` 变成 registry 执行，并把文本结果包成 JSON；
//! 不负责审批或 allowlist——调用方必须传入只含允许工具的 registry。

use std::path::Path;
use std::sync::Arc;

use openbot_tools::{ToolContext, ToolRegistry};
use serde_json::{Value, json};

use crate::bridge::CodeModeToolBridge;

/// 同步桥；`block_on` 只能在阻塞线程调用（code mode 的 execute 已保证）。
pub struct ToolRegistryBridge {
    registry: Arc<ToolRegistry>,
    runtime: tokio::runtime::Handle,
}

impl ToolRegistryBridge {
    #[must_use]
    pub fn new(registry: Arc<ToolRegistry>, runtime: tokio::runtime::Handle) -> Self {
        Self { registry, runtime }
    }
}

impl CodeModeToolBridge for ToolRegistryBridge {
    fn call_tool(&self, name: &str, arguments: Value, cwd: &Path) -> Result<Value, String> {
        let context = ToolContext::new(cwd);
        let output = self
            .runtime
            .block_on(self.registry.execute(name, context, arguments))
            .map_err(|error| error.to_string())?;
        if output.is_error {
            return Err(output.text_content());
        }
        Ok(json!({
            "text": output.text_content(),
            "truncated": output.truncated,
        }))
    }
}

#[cfg(test)]
#[path = "registry_bridge_test.rs"]
mod tests;
