use std::sync::Arc;

use async_trait::async_trait;
use openbot_tools::{Tool, ToolContext, ToolError, ToolOutput};
use serde_json::{Value, json};

use super::*;
use crate::{CodeMode, CodeModeConfig, CodeModeToolBridge, ToolRegistryBridge};

struct NoopBridge;

impl CodeModeToolBridge for NoopBridge {
    fn call_tool(
        &self,
        _name: &str,
        _arguments: Value,
        _cwd: &std::path::Path,
    ) -> Result<Value, String> {
        Ok(json!(null))
    }
}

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
        Ok(ToolOutput::text(format!(
            "echo: {}",
            args["text"].as_str().unwrap_or("")
        )))
    }
}

fn nested_bridge() -> Arc<dyn CodeModeToolBridge> {
    let mut registry = openbot_tools::ToolRegistry::new();
    registry.register(Arc::new(EchoTool)).unwrap();
    Arc::new(ToolRegistryBridge::new(
        Arc::new(registry),
        tokio::runtime::Handle::current(),
    ))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn exec_renders_print_output_and_json_result() {
    let tool = ExecTool::new(
        CodeMode::new(CodeModeConfig::default()),
        Arc::new(NoopBridge),
    );
    let output = tool
        .execute(
            ToolContext::new("."),
            json!({ "code": "print('ran'); ({ ok: true })" }),
        )
        .await
        .unwrap();
    let text = output.text_content();
    assert!(text.contains("ran\nResult:"));
    assert!(text.contains("\"ok\": true"));
    assert!(!output.is_error);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn exec_can_call_allowlisted_nested_tools() {
    let tool = ExecTool::new(CodeMode::new(CodeModeConfig::default()), nested_bridge());
    let output = tool
        .execute(
            ToolContext::new("."),
            json!({ "code": "tools.call('echo', { text: 'hi' }).text" }),
        )
        .await
        .unwrap();
    assert_eq!(output.text_content(), "echo: hi");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn exec_budget_failure_is_model_visible() {
    let config = CodeModeConfig {
        max_instructions: 1_000,
        max_loop_iterations: u64::MAX,
        ..CodeModeConfig::default()
    };
    let tool = ExecTool::new(CodeMode::new(config), Arc::new(NoopBridge));
    let output = tool
        .execute(ToolContext::new("."), json!({ "code": "while (true) {}" }))
        .await
        .unwrap();
    assert!(output.is_error);
    assert!(
        output
            .text_content()
            .contains("instruction budget exhausted")
    );
}

#[tokio::test]
async fn exec_cancel_and_invalid_args_are_explicit() {
    let tool = ExecTool::new(
        CodeMode::new(CodeModeConfig::default()),
        Arc::new(NoopBridge),
    );
    let context = ToolContext::new(".");
    context.cancel.cancel();
    let error = tool
        .execute(context, json!({ "code": "1" }))
        .await
        .expect_err("cancelled");
    assert!(matches!(error, ToolError::Cancelled));

    let error = tool
        .execute(ToolContext::new("."), json!({}))
        .await
        .expect_err("missing code");
    assert!(matches!(error, ToolError::InvalidArgs(_)));
}

#[test]
fn exec_is_high_risk_and_has_a_stable_schema() {
    use openbot_core::RiskLevel;

    let tool = ExecTool::new(
        CodeMode::new(CodeModeConfig::default()),
        Arc::new(NoopBridge),
    );
    assert_eq!(tool.name(), EXEC_TOOL_NAME);
    assert_eq!(tool.risk(&json!({})), RiskLevel::High);
    let definition = tool.definition();
    match definition {
        openbot_model::ToolDefinition::Function {
            name, parameters, ..
        } => {
            assert_eq!(name, "exec");
            assert_eq!(parameters["required"], json!(["code"]));
        }
        other => panic!("unexpected definition: {other:?}"),
    }
}
