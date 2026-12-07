use std::time::Duration;

use openbot_core::{SandboxMode, SecurityProfile};
use serde_json::json;

use super::*;
use crate::tool::Tool;

fn ctx(dir: &std::path::Path) -> ToolContext {
    ToolContext::new(dir).with_security(SecurityProfile {
        sandbox: SandboxMode::DangerFullAccess,
        ..SecurityProfile::default()
    })
}

fn parse(output: &ToolOutput) -> serde_json::Value {
    serde_json::from_str(&output.text_content()).expect("json output")
}

#[tokio::test]
async fn exec_command_returns_output_and_exit_code() {
    let dir = tempfile::tempdir().expect("tempdir");
    let output = ExecCommandTool::new()
        .execute(
            ctx(dir.path()),
            json!({ "cmd": "printf 'hello'", "yield_time_ms": 5000 }),
        )
        .await
        .expect("run");
    let value = parse(&output);
    assert_eq!(value["output"], "hello");
    assert_eq!(value["exit_code"], 0);
    assert!(!output.is_error);
}

#[tokio::test]
async fn exec_command_reports_non_zero_exit_as_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    let output = ExecCommandTool::new()
        .execute(
            ctx(dir.path()),
            json!({ "cmd": "exit 3", "yield_time_ms": 5000 }),
        )
        .await
        .expect("run");
    let value = parse(&output);
    assert_eq!(value["exit_code"], 3);
    assert!(output.is_error);
}

#[tokio::test]
async fn exec_command_rejects_workdir_escape() {
    let dir = tempfile::tempdir().expect("tempdir");
    let error = ExecCommandTool::new()
        .execute(ctx(dir.path()), json!({ "cmd": "pwd", "workdir": "../" }))
        .await
        .expect_err("escape must fail");
    assert!(error.to_string().contains("relative"));
}

#[tokio::test]
async fn exec_command_keeps_running_process_for_write_stdin() {
    let dir = tempfile::tempdir().expect("tempdir");
    let output = ExecCommandTool::new()
        .execute(
            ctx(dir.path()),
            json!({ "cmd": "cat", "yield_time_ms": 250 }),
        )
        .await
        .expect("spawn");
    let value = parse(&output);
    let session_id = value["session_id"].as_u64().expect("session id");

    let polled = WriteStdinTool
        .execute(
            ctx(dir.path()),
            json!({ "session_id": session_id, "chars": "hello\n", "yield_time_ms": 1000 }),
        )
        .await
        .expect("write");
    let value = parse(&polled);
    assert!(value["output"].as_str().unwrap().contains("hello"));

    let closed = WriteStdinTool
        .execute(
            ctx(dir.path()),
            json!({ "session_id": session_id, "chars": "\u{4}", "yield_time_ms": 2000 }),
        )
        .await;
    // cat exits on EOF; either the exit arrives now or a later poll finishes it.
    if let Ok(output) = closed {
        let value = parse(&output);
        assert!(value["exit_code"].is_number() || value["session_id"].is_number());
    }
}

#[tokio::test]
async fn exec_command_times_out_into_session_id() {
    let dir = tempfile::tempdir().expect("tempdir");
    let output = ExecCommandTool::new()
        .execute(
            ctx(dir.path()),
            json!({ "cmd": "sleep 5", "yield_time_ms": 250 }),
        )
        .await
        .expect("spawn");
    let value = parse(&output);
    assert!(value["session_id"].is_number());
    assert!(value["exit_code"].is_null());
    let session_id = value["session_id"].as_u64().unwrap();
    let _ = WriteStdinTool
        .execute(
            ctx(dir.path()),
            json!({ "session_id": session_id, "chars": "\u{3}", "yield_time_ms": 1000 }),
        )
        .await;
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn workspace_write_allows_cwd_and_blocks_home() {
    let dir = tempfile::tempdir().expect("tempdir");
    let ctx = ToolContext::new(dir.path()).with_security(SecurityProfile {
        sandbox: SandboxMode::WorkspaceWrite,
        network: false,
        writable_roots: Vec::new(),
        readable_roots: Vec::new(),
        ..SecurityProfile::default()
    });
    let inside = ExecCommandTool::new()
        .execute(
            ctx.clone(),
            json!({ "cmd": "echo hi > allowed.txt", "yield_time_ms": 5000 }),
        )
        .await
        .expect("inside");
    assert!(!inside.is_error, "inside failed: {:?}", inside);
    assert_eq!(
        std::fs::read_to_string(dir.path().join("allowed.txt"))
            .expect("read")
            .trim(),
        "hi"
    );

    let target = format!("$HOME/.openbot-sandbox-test-{}", std::process::id());
    let outside = ExecCommandTool::new()
        .execute(
            ctx,
            json!({ "cmd": format!("echo hi > {target}"), "yield_time_ms": 5000 }),
        )
        .await
        .expect("outside");
    assert!(outside.is_error, "home write must be denied: {:?}", outside);
    assert!(outside.text_content().contains("Operation not permitted"));
}

#[tokio::test]
async fn cancellation_kills_the_process() {
    let dir = tempfile::tempdir().expect("tempdir");
    let context = ctx(dir.path());
    let cancel = context.cancel.clone();
    let task = tokio::spawn(async move {
        ExecCommandTool::new()
            .execute(context, json!({ "cmd": "sleep 5", "yield_time_ms": 5000 }))
            .await
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    cancel.cancel();
    let result = task.await.expect("join");
    assert!(matches!(result, Err(ToolError::Cancelled)));
}

#[tokio::test]
async fn session_ids_are_scoped_per_conversation() {
    let dir = tempfile::tempdir().expect("tempdir");
    let owner = ctx(dir.path()).with_scope("session-a");
    let output = ExecCommandTool::new()
        .execute(owner, json!({ "cmd": "cat", "yield_time_ms": 250 }))
        .await
        .expect("spawn");
    let value = parse(&output);
    let session_id = value["session_id"].as_u64().expect("session id");
    let other = ctx(dir.path()).with_scope("session-b");
    let error = WriteStdinTool
        .execute(
            other,
            json!({ "session_id": session_id, "chars": "nope\n" }),
        )
        .await
        .expect_err("cross-scope");
    assert!(error.to_string().contains("unknown session"));
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn workspace_write_can_run_cargo_version() {
    let dir = tempfile::tempdir().expect("tempdir");
    let ctx = ToolContext::new(dir.path()).with_security(SecurityProfile {
        sandbox: SandboxMode::WorkspaceWrite,
        network: false,
        writable_roots: Vec::new(),
        readable_roots: Vec::new(),
        ..SecurityProfile::default()
    });
    let output = ExecCommandTool::new()
        .execute(
            ctx,
            json!({ "cmd": "cargo --version", "yield_time_ms": 10000 }),
        )
        .await
        .expect("cargo");
    assert!(
        !output.is_error,
        "cargo failed under seatbelt: {}",
        output.text_content()
    );
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn allowlisted_network_goes_through_proxy() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("listener");
    let port = listener.local_addr().expect("addr").port();
    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.expect("accept");
        let mut buffer = [0_u8; 1024];
        let _ = stream.read(&mut buffer).await;
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
            .await
            .expect("write");
    });
    let dir = tempfile::tempdir().expect("tempdir");
    let ctx = ToolContext::new(dir.path()).with_security(SecurityProfile {
        network: true,
        network_allow: vec!["127.0.0.1".to_owned()],
        ..SecurityProfile::default()
    });
    let output = ExecCommandTool::new()
        .execute(
            ctx,
            json!({
                "cmd": format!("curl -s http://127.0.0.1:{port}/hello"),
                "yield_time_ms": 10000
            }),
        )
        .await
        .expect("curl");
    assert!(!output.is_error, "{}", output.text_content());
    assert!(output.text_content().contains("ok"));
}

#[cfg(unix)]
#[tokio::test]
async fn tty_true_allocates_a_real_pty() {
    let dir = tempfile::tempdir().expect("tempdir");
    let output = ExecCommandTool::new()
        .execute(
            ctx(dir.path()),
            json!({ "cmd": "tty", "tty": true, "yield_time_ms": 5000 }),
        )
        .await
        .expect("tty");
    assert!(!output.is_error, "{}", output.text_content());
    assert!(
        output.text_content().contains("/dev/"),
        "{}",
        output.text_content()
    );
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn unreadable_glob_blocks_matching_files() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join(".env"), "SECRET=1\n").expect("write");
    let ctx = ToolContext::new(dir.path()).with_security(SecurityProfile {
        unreadable_globs: vec!["**/.env".to_owned()],
        ..SecurityProfile::default()
    });
    let output = ExecCommandTool::new()
        .execute(ctx, json!({ "cmd": "cat .env", "yield_time_ms": 5000 }))
        .await
        .expect("run");
    assert!(output.is_error, "{}", output.text_content());
    assert!(
        output.text_content().contains("Operation not permitted"),
        "{}",
        output.text_content()
    );
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn cpu_rlimit_terminates_runaway_command() {
    let dir = tempfile::tempdir().expect("tempdir");
    let ctx = ToolContext::new(dir.path()).with_security(SecurityProfile {
        cpu_seconds: 1,
        ..SecurityProfile::default()
    });
    let started = std::time::Instant::now();
    let output = ExecCommandTool::new()
        .execute(
            ctx,
            json!({ "cmd": "while :; do :; done", "yield_time_ms": 10000 }),
        )
        .await
        .expect("run");
    assert!(output.is_error, "{}", output.text_content());
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
}
