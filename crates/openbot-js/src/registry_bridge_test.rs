use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use openbot_tools::{Tool, ToolContext, ToolError, ToolOutput};
use serde_json::{Value, json};

use super::*;
use crate::{CodeMode, CodeModeConfig, CodeModeError};

struct EchoTool;

#[async_trait]
impl Tool for EchoTool {
    fn name(&self) -> &str {
        "echo"
    }

    fn description(&self) -> &str {
        "echo"
    }

    fn parameters(&self) -> Value {
        json!({ "type": "object" })
    }

    async fn execute(&self, _ctx: ToolContext, args: Value) -> Result<ToolOutput, ToolError> {
        if args["fail"].as_bool() == Some(true) {
            return Ok(ToolOutput::error("tool failed"));
        }
        Ok(ToolOutput::text(format!(
            "echo: {}",
            args["text"].as_str().unwrap_or("")
        )))
    }
}

struct CwdTool;

#[async_trait]
impl Tool for CwdTool {
    fn name(&self) -> &str {
        "cwd"
    }

    fn description(&self) -> &str {
        "report cwd"
    }

    fn parameters(&self) -> Value {
        json!({ "type": "object" })
    }

    async fn execute(&self, ctx: ToolContext, _args: Value) -> Result<ToolOutput, ToolError> {
        Ok(ToolOutput::text(ctx.cwd.display().to_string()))
    }
}

fn bridge() -> ToolRegistryBridge {
    let mut registry = openbot_tools::ToolRegistry::new();
    registry.register(Arc::new(EchoTool)).unwrap();
    registry.register(Arc::new(CwdTool)).unwrap();
    ToolRegistryBridge::new(Arc::new(registry), tokio::runtime::Handle::current())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bridge_executes_registry_tools_and_returns_text_envelope() {
    let outcome = CodeMode::new(CodeModeConfig::default())
        .execute(
            "const result = tools.call('echo', { text: 'hi' }); result.text",
            Arc::new(bridge()),
            PathBuf::from("."),
        )
        .await
        .expect("code mode");
    assert_eq!(outcome.value, json!("echo: hi"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bridge_turns_tool_errors_into_javascript_errors() {
    let error = CodeMode::new(CodeModeConfig::default())
        .execute(
            "tools.call('echo', { fail: true })",
            Arc::new(bridge()),
            PathBuf::from("."),
        )
        .await
        .expect_err("tool error");
    assert!(matches!(error, CodeModeError::Js { message } if message.contains("tool failed")));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bridge_only_exposes_tools_in_the_nested_registry() {
    let error = CodeMode::new(CodeModeConfig::default())
        .execute(
            "tools.call('shell', { command: 'echo hi' })",
            Arc::new(bridge()),
            PathBuf::from("."),
        )
        .await
        .expect_err("tool not allowed");
    assert!(matches!(error, CodeModeError::Js { message } if message.contains("unknown tool")));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bridge_forwards_the_current_session_cwd() {
    let cwd = PathBuf::from("/tmp/openbot-session-cwd");
    let outcome = CodeMode::new(CodeModeConfig::default())
        .execute(
            "tools.call('cwd', {}).text",
            Arc::new(bridge()),
            cwd.clone(),
        )
        .await
        .expect("code mode");
    assert_eq!(outcome.value, json!(cwd.display().to_string()));
}
