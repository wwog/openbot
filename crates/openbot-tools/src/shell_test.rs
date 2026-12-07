use std::sync::Arc;

use super::*;
use crate::registry::ToolRegistry;

fn ctx(dir: &std::path::Path) -> ToolContext {
    ToolContext::new(dir)
}

#[tokio::test]
async fn echo_runs_in_workspace() {
    let dir = tempfile::tempdir().expect("tempdir");
    let output = ShellTool::new()
        .execute(ctx(dir.path()), json!({ "command": "printf hello" }))
        .await
        .expect("execute");
    assert!(!output.is_error);
    assert_eq!(output.text_content(), "hello");
}

#[tokio::test]
async fn relative_workdir_is_honored() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir(dir.path().join("sub")).expect("mkdir");
    let output = ShellTool::new()
        .execute(
            ctx(dir.path()),
            json!({ "command": "pwd", "workdir": "sub" }),
        )
        .await
        .expect("execute");
    assert!(output.text_content().trim().ends_with("/sub"));
}

#[tokio::test]
async fn workdir_escape_is_rejected() {
    let dir = tempfile::tempdir().expect("tempdir");
    let err = ShellTool::new()
        .execute(
            ctx(dir.path()),
            json!({ "command": "pwd", "workdir": "../" }),
        )
        .await
        .expect_err("escape");
    assert!(matches!(err, ToolError::InvalidArgs(_)));
}

#[tokio::test]
async fn non_zero_exit_is_a_model_visible_error_result() {
    let dir = tempfile::tempdir().expect("tempdir");
    let output = ShellTool::new()
        .execute(ctx(dir.path()), json!({ "command": "exit 7" }))
        .await
        .expect("execute");
    assert!(output.is_error);
    assert!(output.text_content().contains("[exit 7]"));
}

#[tokio::test]
async fn large_output_is_truncated_and_process_killed() {
    let dir = tempfile::tempdir().expect("tempdir");
    let output = ShellTool::new()
        .with_max_output_bytes(100)
        .execute(
            ctx(dir.path()),
            json!({ "command": "i=0; while [ $i -lt 1000 ]; do printf 'aaaaaaaaaa'; i=$((i+1)); done" }),
        )
        .await
        .expect("execute");
    assert!(output.truncated);
    assert!(output.text_content().len() <= 100);
}

#[tokio::test]
async fn registry_timeout_kills_shell() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut registry = ToolRegistry::new();
    registry
        .register(Arc::new(
            ShellTool::new().with_timeout(Duration::from_millis(30)),
        ))
        .expect("register");
    let err = registry
        .execute("shell", ctx(dir.path()), json!({ "command": "sleep 5" }))
        .await
        .expect_err("timeout");
    assert_eq!(err, ToolError::Timeout);
}

#[test]
fn risk_classification_covers_read_write_and_destructive() {
    assert_eq!(classify("ls -la"), RiskLevel::Low);
    assert_eq!(classify("cat a | head -n 2"), RiskLevel::Low);
    assert_eq!(classify("cargo test"), RiskLevel::Medium);
    assert_eq!(classify("echo x > out.txt"), RiskLevel::High);
    assert_eq!(classify("rm -rf target"), RiskLevel::High);
    assert_eq!(classify("curl https://example.com"), RiskLevel::High);
    assert_eq!(classify("   "), RiskLevel::High);
}

#[test]
fn shell_tool_schema_is_golden() {
    let definition = ShellTool::new().definition();
    assert_eq!(
        serde_json::to_value(definition).expect("schema"),
        json!({
            "type": "function",
            "name": "shell",
            "description": "Run a shell command in the workspace. Returns stdout and stderr; non-zero exit is reported as an error result.",
            "parameters": {
                "type": "object",
                "properties": {
                    "command": { "type": "string", "description": "Shell command to execute" },
                    "workdir": { "type": "string", "description": "Optional relative working directory inside the workspace" }
                },
                "required": ["command"],
                "additionalProperties": false
            }
        })
    );
}
