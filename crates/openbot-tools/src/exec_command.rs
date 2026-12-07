//! exec_command / write_stdin：codex 统一执行工具的参数与返回契约。
//! 负责 schema、yield 参数、沙箱包装和结果 JSON；进程会话细节在 `exec_session`。
//! 不负责审批与调度；未完成的进程留给 `write_stdin` 续接。

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use openbot_core::RiskLevel;
use serde_json::{Value, json};

use crate::exec_policy::{apply_additional_permissions, build_argv, classify};
use crate::exec_session::{self, ExecSession, WaitOutcome};
use crate::security::{NetworkMode, resolve_workdir, sandboxed_command};
use crate::tool::{Tool, ToolContext, ToolError, ToolOutput};

const DEFAULT_YIELD_MS: u64 = 10_000;
const MIN_YIELD_MS: u64 = 250;
const MAX_YIELD_MS: u64 = 30_000;
const DEFAULT_MAX_OUTPUT_TOKENS: u64 = 10_000;

/// exec_command 工具；参数与 codex 保持一致。
pub struct ExecCommandTool {
    timeout: Duration,
}

impl Default for ExecCommandTool {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(60),
        }
    }
}

impl ExecCommandTool {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait]
impl Tool for ExecCommandTool {
    fn name(&self) -> &str {
        "exec_command"
    }

    fn description(&self) -> &str {
        "Runs a command in a PTY, returning output or a session ID for ongoing interaction."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "cmd": { "type": "string", "description": "Shell command to execute." },
                "workdir": {
                    "type": "string",
                    "description": "Working directory for the command. Defaults to the turn cwd."
                },
                "tty": {
                    "type": "boolean",
                    "description": "True allocates a PTY for the command; false or omitted uses plain pipes."
                },
                "yield_time_ms": {
                    "type": "number",
                    "description": "Wait before yielding output. Defaults to 10000 ms; effective range is 250-30000 ms."
                },
                "max_output_tokens": {
                    "type": "number",
                    "description": "Output token budget. Defaults to 10000 tokens; larger requests may be capped by policy."
                },
                "shell": {
                    "type": "string",
                    "description": "Shell binary to launch. Defaults to the user's default shell."
                },
                "login": {
                    "type": "boolean",
                    "description": "Request login-shell startup. Omit to inherit."
                },
                "sandbox_permissions": {
                    "type": "string",
                    "enum": ["use_default", "with_additional_permissions", "require_escalated"],
                    "description": "Per-command sandbox override. Defaults to `use_default`; use `with_additional_permissions` with `additional_permissions`, or `require_escalated` for unsandboxed execution."
                },
                "additional_permissions": {
                    "type": "object",
                    "description": "Sandboxed filesystem or network access for this command; only with `sandbox_permissions: \"with_additional_permissions\"`.",
                    "properties": {
                        "network": {
                            "type": "object",
                            "properties": {
                                "enabled": { "type": "boolean" }
                            },
                            "additionalProperties": false
                        },
                        "file_system": {
                            "type": "object",
                            "properties": {
                                "read": { "type": "array", "items": { "type": "string" } },
                                "write": { "type": "array", "items": { "type": "string" } }
                            },
                            "additionalProperties": false
                        }
                    },
                    "additionalProperties": false
                },
                "justification": {
                    "type": "string",
                    "description": "User-facing approval question for `require_escalated`; omit otherwise."
                },
                // codex 的 on_request prompt 会让模型提供该字段；保留 schema 以避免提示词与工具
                // 契约冲突。OpenBot 当前审批不持久化可复用规则，字段只出现在审批参数里。
                "prefix_rule": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "Reusable approval prefix for `cmd`, only with `sandbox_permissions: \"require_escalated\"`."
                }
            },
            "required": ["cmd"],
            "additionalProperties": false
        })
    }

    fn risk(&self, args: &Value) -> RiskLevel {
        if args
            .get("sandbox_permissions")
            .and_then(Value::as_str)
            .is_some_and(|value| value != "use_default")
        {
            return RiskLevel::High;
        }
        classify(args.get("cmd").and_then(Value::as_str).unwrap_or(""))
    }

    fn timeout(&self) -> Duration {
        self.timeout
    }

    async fn execute(&self, mut ctx: ToolContext, args: Value) -> Result<ToolOutput, ToolError> {
        // 提权已在 worker 走审批；批准后只影响本次命令。
        match args
            .get("sandbox_permissions")
            .and_then(Value::as_str)
            .unwrap_or("use_default")
        {
            "require_escalated" => {
                ctx.security.sandbox = openbot_core::SandboxMode::DangerFullAccess;
            }
            "with_additional_permissions" => {
                apply_additional_permissions(&mut ctx.security, &args);
            }
            _ => {}
        }
        let scope = ctx.scope.clone();
        let cmd = args
            .get("cmd")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|cmd| !cmd.is_empty())
            .ok_or_else(|| ToolError::InvalidArgs("cmd is required".into()))?;
        let workdir = resolve_workdir(&ctx.cwd, args.get("workdir").and_then(Value::as_str))?;
        if !workdir.is_dir() {
            return Err(ToolError::InvalidArgs(format!(
                "workdir is not a directory: {}",
                workdir.display()
            )));
        }
        let yield_ms = clamp_yield(args.get("yield_time_ms").and_then(Value::as_u64));
        let max_bytes = token_budget(args.get("max_output_tokens").and_then(Value::as_u64));
        let shell = args
            .get("shell")
            .and_then(Value::as_str)
            .filter(|shell| !shell.trim().is_empty())
            .unwrap_or("/bin/sh");
        let login = args.get("login").and_then(Value::as_bool).unwrap_or(true);
        let tty = args.get("tty").and_then(Value::as_bool).unwrap_or(false);

        let argv = build_argv(shell, login, cmd);
        // allowlist 非空时只放行本机代理；danger_full_access 由用户显式选择，不再套代理。
        let proxy = if ctx.security.sandbox != openbot_core::SandboxMode::DangerFullAccess
            && ctx.security.network_allowlisted()
        {
            Some(
                crate::net_proxy::start(ctx.security.network_allow.clone())
                    .await
                    .map_err(|error| {
                        ToolError::Internal(format!("failed to start network proxy: {error}"))
                    })?,
            )
        } else {
            None
        };
        let network = match (&proxy, ctx.security.network) {
            (Some(proxy), _) => NetworkMode::Proxy(proxy.addr()),
            (None, true) => NetworkMode::Full,
            (None, false) => NetworkMode::None,
        };
        let mut command = sandboxed_command(&ctx, &argv, &workdir, network, tty)?;
        let pty = if tty {
            Some(
                crate::pty::open()
                    .map_err(|error| ToolError::Internal(format!("failed to open PTY: {error}")))?,
            )
        } else {
            None
        };
        if let Some((_, slave)) = &pty {
            let fd = crate::pty::raw_fd(slave);
            command
                .stdin(crate::pty::dup_stdio(fd).map_err(pty_error)?)
                .stdout(crate::pty::dup_stdio(fd).map_err(pty_error)?)
                .stderr(crate::pty::dup_stdio(fd).map_err(pty_error)?);
        } else {
            command
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped());
        }
        let mut child = command
            .spawn()
            .map_err(|error| ToolError::Internal(format!("failed to spawn command: {error}")))?;

        let session = if let Some((master, slave)) = pty {
            // 子进程已拿到 dup 的 slave fd；父进程关闭原 slave，避免 PTY 永不 EOF。
            drop(slave);
            let file = tokio::fs::File::from_std(master);
            let (read, write) = tokio::io::split(file);
            let session = Arc::new(ExecSession::new(
                child,
                Some(Box::new(write) as exec_session::SessionStdin),
                max_bytes,
                proxy,
            ));
            exec_session::spawn_reader(read, session.clone(), false);
            session
        } else {
            let stdout = child
                .stdout
                .take()
                .ok_or_else(|| ToolError::Internal("command stdout missing".into()))?;
            let stderr = child
                .stderr
                .take()
                .ok_or_else(|| ToolError::Internal("command stderr missing".into()))?;
            let stdin = child
                .stdin
                .take()
                .map(|stdin| Box::new(stdin) as exec_session::SessionStdin);
            let session = Arc::new(ExecSession::new(child, stdin, max_bytes, proxy));
            exec_session::spawn_reader(stdout, session.clone(), false);
            exec_session::spawn_reader(stderr, session.clone(), true);
            session
        };

        let outcome = exec_session::wait_for_output(&session, yield_ms, ctx.cancel.clone()).await?;
        match outcome {
            WaitOutcome::Exited(status) => {
                // 进程退出后 reader 可能还在排空管道；等它们结束，最多 100ms。
                session.drain_readers(Duration::from_millis(100)).await;
                let (output, truncated, _) = session.take_output();
                Ok(render_result(RunResult {
                    output,
                    truncated,
                    exit_code: status.code(),
                    success: status.success(),
                    session_id: None,
                    wall_time_seconds: session.wall_time(),
                    original_token_count: None,
                }))
            }
            WaitOutcome::Running => {
                let id = session.id;
                exec_session::register(&scope, session.clone()).await;
                let (output, truncated, _) = session.take_output();
                Ok(render_result(RunResult {
                    output,
                    truncated,
                    exit_code: None,
                    success: true,
                    session_id: Some(id),
                    wall_time_seconds: session.wall_time(),
                    original_token_count: None,
                }))
            }
            WaitOutcome::Cancelled => {
                exec_session::kill_tree(&session);
                Err(ToolError::Cancelled)
            }
        }
    }
}

fn render_result(result: RunResult) -> ToolOutput {
    let mut value = json!({
        "wall_time_seconds": result.wall_time_seconds,
        "output": result.output,
    });
    if let Some(exit_code) = result.exit_code {
        value["exit_code"] = json!(exit_code);
    }
    if let Some(session_id) = result.session_id {
        value["session_id"] = json!(session_id);
    }
    if result.truncated {
        value["original_token_count"] = json!(result.original_token_count);
        value["truncated"] = json!(true);
    }
    ToolOutput {
        parts: vec![openbot_model::ContentPart::Text(value.to_string())],
        is_error: !result.success,
        truncated: result.truncated,
    }
}

struct RunResult {
    output: String,
    truncated: bool,
    exit_code: Option<i32>,
    success: bool,
    session_id: Option<u64>,
    wall_time_seconds: f64,
    original_token_count: Option<u64>,
}

/// write_stdin：向已有会话写入字符并返回增量输出。
pub struct WriteStdinTool;

#[async_trait]
impl Tool for WriteStdinTool {
    fn name(&self) -> &str {
        "write_stdin"
    }

    fn description(&self) -> &str {
        "Writes characters to an existing unified exec session and returns recent output."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "session_id": {
                    "type": "number",
                    "description": "Identifier of the running unified exec session."
                },
                "chars": {
                    "type": "string",
                    "description": "Bytes to write to stdin. Defaults to empty, which polls without writing."
                },
                "yield_time_ms": {
                    "type": "number",
                    "description": "Wait before yielding output. Non-empty writes default to 250 ms and cap at 30000 ms; empty polls wait 5000-300000 ms by default."
                },
                "max_output_tokens": {
                    "type": "number",
                    "description": "Output token budget. Defaults to 10000 tokens; larger requests may be capped by policy."
                }
            },
            "required": ["session_id"],
            "additionalProperties": false
        })
    }

    fn risk(&self, _args: &Value) -> RiskLevel {
        RiskLevel::Medium
    }

    async fn execute(&self, ctx: ToolContext, args: Value) -> Result<ToolOutput, ToolError> {
        let session_id = args
            .get("session_id")
            .and_then(Value::as_u64)
            .ok_or_else(|| ToolError::InvalidArgs("session_id is required".into()))?;
        let chars = args.get("chars").and_then(Value::as_str).unwrap_or("");
        let session = exec_session::get(&ctx.scope, session_id)
            .await
            .ok_or_else(|| ToolError::InvalidArgs(format!("unknown session {session_id}")))?;
        if !chars.is_empty() {
            let mut stdin = session.stdin.lock().await;
            let Some(stdin) = stdin.as_mut() else {
                return Err(ToolError::InvalidArgs(format!(
                    "session {session_id} has no stdin"
                )));
            };
            use tokio::io::AsyncWriteExt;
            stdin
                .write_all(chars.as_bytes())
                .await
                .map_err(|error| ToolError::Internal(error.to_string()))?;
            stdin
                .flush()
                .await
                .map_err(|error| ToolError::Internal(error.to_string()))?;
        }
        let default_yield = if chars.is_empty() { 5_000 } else { 250 };
        let max_yield = if chars.is_empty() {
            300_000
        } else {
            MAX_YIELD_MS
        };
        let yield_ms = args
            .get("yield_time_ms")
            .and_then(Value::as_u64)
            .unwrap_or(default_yield)
            .clamp(MIN_YIELD_MS, max_yield);
        let outcome = exec_session::wait_for_output(&session, yield_ms, ctx.cancel.clone()).await?;
        if matches!(outcome, WaitOutcome::Exited(_)) {
            session.drain_readers(Duration::from_millis(100)).await;
        }
        let (output, truncated, total_bytes) = session.take_output();
        match outcome {
            WaitOutcome::Exited(status) => {
                exec_session::remove(&ctx.scope, session_id).await;
                Ok(render_result(RunResult {
                    output,
                    truncated,
                    exit_code: status.code(),
                    success: status.success(),
                    session_id: None,
                    wall_time_seconds: session.wall_time(),
                    original_token_count: truncated.then_some(total_bytes / 4),
                }))
            }
            WaitOutcome::Running => Ok(render_result(RunResult {
                output,
                truncated,
                exit_code: None,
                success: true,
                session_id: Some(session_id),
                wall_time_seconds: session.wall_time(),
                original_token_count: truncated.then_some(total_bytes / 4),
            })),
            WaitOutcome::Cancelled => Err(ToolError::Cancelled),
        }
    }
}

fn pty_error(error: std::io::Error) -> ToolError {
    ToolError::Internal(format!("failed to attach PTY: {error}"))
}

fn clamp_yield(value: Option<u64>) -> u64 {
    value
        .unwrap_or(DEFAULT_YIELD_MS)
        .clamp(MIN_YIELD_MS, MAX_YIELD_MS)
}

fn token_budget(value: Option<u64>) -> usize {
    let tokens = value
        .filter(|value| *value > 0)
        .unwrap_or(DEFAULT_MAX_OUTPUT_TOKENS);
    usize::try_from(tokens.saturating_mul(4).min(1_000_000)).unwrap_or(1_000_000)
}

#[cfg(test)]
#[path = "exec_command_test.rs"]
mod tests;
