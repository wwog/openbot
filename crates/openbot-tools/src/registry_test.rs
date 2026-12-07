use std::time::Duration;

use async_trait::async_trait;
use serde_json::json;

use super::*;

struct EchoTool;

#[async_trait]
impl Tool for EchoTool {
    fn name(&self) -> &str {
        "echo"
    }

    fn description(&self) -> &str {
        "echo text"
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": { "text": { "type": "string" } },
            "required": ["text"]
        })
    }

    async fn execute(&self, _ctx: ToolContext, args: Value) -> Result<ToolOutput, ToolError> {
        let text = args
            .get("text")
            .and_then(Value::as_str)
            .ok_or_else(|| ToolError::InvalidArgs("text is required".into()))?;
        Ok(ToolOutput::text(text))
    }
}

struct NamedTool(&'static str);

#[async_trait]
impl Tool for NamedTool {
    fn name(&self) -> &str {
        self.0
    }

    fn description(&self) -> &str {
        "named"
    }

    fn parameters(&self) -> Value {
        json!({ "type": "object" })
    }

    async fn execute(&self, _ctx: ToolContext, _args: Value) -> Result<ToolOutput, ToolError> {
        Ok(ToolOutput::text("done"))
    }
}

struct PanicTool;

#[async_trait]
impl Tool for PanicTool {
    fn name(&self) -> &str {
        "panic"
    }

    fn description(&self) -> &str {
        "panics"
    }

    fn parameters(&self) -> Value {
        json!({ "type": "object" })
    }

    async fn execute(&self, _ctx: ToolContext, _args: Value) -> Result<ToolOutput, ToolError> {
        panic!("intentional tool panic");
    }
}

struct SlowTool;

#[async_trait]
impl Tool for SlowTool {
    fn name(&self) -> &str {
        "slow"
    }

    fn description(&self) -> &str {
        "sleeps"
    }

    fn parameters(&self) -> Value {
        json!({ "type": "object" })
    }

    fn timeout(&self) -> Duration {
        Duration::from_millis(20)
    }

    async fn execute(&self, _ctx: ToolContext, _args: Value) -> Result<ToolOutput, ToolError> {
        tokio::time::sleep(Duration::from_secs(5)).await;
        Ok(ToolOutput::text("late"))
    }
}

struct HangTool;

#[async_trait]
impl Tool for HangTool {
    fn name(&self) -> &str {
        "hang"
    }

    fn description(&self) -> &str {
        "waits for cancel"
    }

    fn parameters(&self) -> Value {
        json!({ "type": "object" })
    }

    async fn execute(&self, ctx: ToolContext, _args: Value) -> Result<ToolOutput, ToolError> {
        ctx.cancel.cancelled().await;
        Err(ToolError::Cancelled)
    }
}

fn registry() -> ToolRegistry {
    let mut registry = ToolRegistry::new();
    registry.register(Arc::new(EchoTool)).expect("echo");
    registry
        .register(Arc::new(NamedTool("zeta")))
        .expect("zeta");
    registry
        .register(Arc::new(NamedTool("alpha")))
        .expect("alpha");
    registry
}

#[test]
fn duplicate_registration_is_rejected() {
    let mut registry = ToolRegistry::new();
    registry.register(Arc::new(EchoTool)).expect("first");
    let err = registry
        .register(Arc::new(EchoTool))
        .expect_err("duplicate");
    assert!(matches!(err, ToolError::InvalidArgs(_)));
}

#[test]
fn definitions_are_filtered_and_sorted() {
    let registry = registry();
    let policy = ToolPolicy {
        allow: vec!["zeta".into(), "echo".into()],
        deny: vec![],
        approval: openbot_core::ApprovalPolicy::Never,
    };
    let names = registry
        .definitions(&policy)
        .iter()
        .map(|definition| match definition {
            ToolDefinition::Function { name, .. } => name.clone(),
            _ => panic!("expected function"),
        })
        .collect::<Vec<_>>();
    assert_eq!(names, vec!["echo", "zeta"]);
}

#[tokio::test]
async fn unknown_tool_is_unavailable() {
    let registry = registry();
    let err = registry
        .execute("missing", ToolContext::new("/tmp"), json!({}))
        .await
        .expect_err("unknown");
    assert!(matches!(err, ToolError::Unavailable(_)));
}

#[tokio::test]
async fn panic_is_converted_to_tool_error() {
    let mut registry = ToolRegistry::new();
    registry.register(Arc::new(PanicTool)).expect("panic tool");
    let err = registry
        .execute("panic", ToolContext::new("/tmp"), json!({}))
        .await
        .expect_err("panic");
    assert!(matches!(err, ToolError::Panic(_)));
}

#[tokio::test]
async fn timeout_aborts_the_tool_task() {
    let mut registry = ToolRegistry::new();
    registry.register(Arc::new(SlowTool)).expect("slow tool");
    let err = registry
        .execute("slow", ToolContext::new("/tmp"), json!({}))
        .await
        .expect_err("timeout");
    assert_eq!(err, ToolError::Timeout);
}

#[tokio::test]
async fn cancellation_wakes_the_tool() {
    let mut registry = ToolRegistry::new();
    registry.register(Arc::new(HangTool)).expect("hang tool");
    let ctx = ToolContext::new("/tmp");
    let cancel = ctx.cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(10)).await;
        cancel.cancel();
    });
    let err = registry
        .execute("hang", ctx, json!({}))
        .await
        .expect_err("cancel");
    assert_eq!(err, ToolError::Cancelled);
}

struct LongOutputTool;

#[async_trait]
impl Tool for LongOutputTool {
    fn name(&self) -> &str {
        "long"
    }

    fn description(&self) -> &str {
        "long output"
    }

    fn parameters(&self) -> Value {
        json!({ "type": "object" })
    }

    fn max_output_bytes(&self) -> usize {
        4
    }

    async fn execute(&self, _ctx: ToolContext, _args: Value) -> Result<ToolOutput, ToolError> {
        Ok(ToolOutput::text("0123456789"))
    }
}

#[tokio::test]
async fn registry_enforces_each_tools_output_budget() {
    let mut registry = ToolRegistry::new();
    registry
        .register(Arc::new(LongOutputTool))
        .expect("long tool");
    let output = registry
        .execute("long", ToolContext::new("/tmp"), json!({}))
        .await
        .expect("output");
    assert!(output.truncated);
    assert_eq!(output.text_content(), "0123");
}
