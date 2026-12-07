//! shell 工具：在 session cwd 下执行 `/bin/sh -c`，捕获并截断输出。
//! 风险分级只用于审批提示，不是安全边界；真正隔离靠 sandbox/runtime。
//! 进程设置 kill_on_drop，registry 超时/取消时不会留下孤儿进程。

use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use async_trait::async_trait;
use openbot_core::RiskLevel;
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;

use crate::tool::{Tool, ToolContext, ToolError, ToolOutput, combine_output};

/// shell 工具；默认 30s、64KB 输出上限。
pub struct ShellTool {
    timeout: Duration,
    max_output_bytes: usize,
}

impl Default for ShellTool {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(30),
            max_output_bytes: 64 * 1024,
        }
    }
}

impl ShellTool {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    #[must_use]
    pub fn with_max_output_bytes(mut self, max_output_bytes: usize) -> Self {
        self.max_output_bytes = max_output_bytes;
        self
    }
}

#[async_trait]
impl Tool for ShellTool {
    fn name(&self) -> &str {
        "shell"
    }

    fn description(&self) -> &str {
        "Run a shell command in the workspace. Returns stdout and stderr; non-zero exit is reported as an error result."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "command": { "type": "string", "description": "Shell command to execute" },
                "workdir": { "type": "string", "description": "Optional relative working directory inside the workspace" }
            },
            "required": ["command"],
            "additionalProperties": false
        })
    }

    fn risk(&self, args: &Value) -> RiskLevel {
        classify(args.get("command").and_then(Value::as_str).unwrap_or(""))
    }

    fn timeout(&self) -> Duration {
        self.timeout
    }

    fn max_output_bytes(&self) -> usize {
        self.max_output_bytes
    }

    async fn execute(&self, ctx: ToolContext, args: Value) -> Result<ToolOutput, ToolError> {
        let command = args
            .get("command")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|command| !command.is_empty())
            .ok_or_else(|| ToolError::InvalidArgs("command is required".into()))?;
        let workdir = resolve_workdir(&ctx.cwd, args.get("workdir").and_then(Value::as_str))?;

        let mut child = Command::new("/bin/sh")
            .arg("-c")
            .arg(command)
            .current_dir(&workdir)
            .env_clear()
            .env(
                "PATH",
                std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into()),
            )
            .env("HOME", std::env::var("HOME").unwrap_or_default())
            .env("LANG", std::env::var("LANG").unwrap_or_else(|_| "C".into()))
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|error| ToolError::Internal(format!("failed to spawn shell: {error}")))?;

        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| ToolError::Internal("shell stdout missing".into()))?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| ToolError::Internal("shell stderr missing".into()))?;
        let limit = self.max_output_bytes;
        let (stdout_result, stderr_result) =
            tokio::join!(read_limited(stdout, limit), read_limited(stderr, limit));
        let (stdout_text, stdout_truncated) =
            stdout_result.map_err(|error| ToolError::Internal(error.to_string()))?;
        let (stderr_text, stderr_truncated) =
            stderr_result.map_err(|error| ToolError::Internal(error.to_string()))?;
        let truncated = stdout_truncated || stderr_truncated;
        if truncated {
            // 输出超过上限时不再等进程自然结束；kill 后 wait 回收僵尸。
            let _ = child.kill().await;
        }
        let status = child
            .wait()
            .await
            .map_err(|error| ToolError::Internal(format!("failed to wait shell: {error}")))?;

        let (mut text, cut) = combine_output(&stdout_text, &stderr_text, limit);
        if !status.success() {
            let code = status
                .code()
                .map_or_else(|| "signal".to_owned(), |code| code.to_string());
            text.push_str(&format!("\n[exit {code}]"));
        }
        // 退出状态也是输出的一部分；补完后统一再截断一次，保证上限是硬门禁。
        let (text, final_cut) = crate::tool::truncate_utf8(&text, limit);
        Ok(ToolOutput {
            parts: vec![openbot_model::ContentPart::Text(text)],
            is_error: !status.success(),
            truncated: truncated || cut || final_cut,
        })
    }
}

/// 只允许 cwd 内的相对路径；absolute 和 `..` 直接拒绝。
fn resolve_workdir(cwd: &Path, workdir: Option<&str>) -> Result<PathBuf, ToolError> {
    let Some(workdir) = workdir else {
        return Ok(cwd.to_path_buf());
    };
    let path = Path::new(workdir);
    if path.is_absolute()
        || path.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err(ToolError::InvalidArgs(
            "workdir must be a relative path inside the workspace".into(),
        ));
    }
    Ok(cwd.join(path))
}

async fn read_limited<R: AsyncRead + Unpin>(
    mut reader: R,
    limit: usize,
) -> std::io::Result<(String, bool)> {
    let mut output = Vec::with_capacity(limit.min(8 * 1024));
    let mut buffer = [0_u8; 8 * 1024];
    let mut truncated = false;
    loop {
        let read = reader.read(&mut buffer).await?;
        if read == 0 {
            break;
        }
        if output.len() + read > limit {
            let remaining = limit.saturating_sub(output.len());
            output.extend_from_slice(&buffer[..remaining]);
            truncated = true;
            break;
        }
        output.extend_from_slice(&buffer[..read]);
    }
    Ok((String::from_utf8_lossy(&output).into_owned(), truncated))
}

const READ_ONLY_COMMANDS: &[&str] = &[
    "ls", "pwd", "cat", "head", "tail", "wc", "rg", "grep", "find", "which", "echo", "printf",
    "du", "df", "stat", "file", "sed",
];

const HIGH_RISK_MARKERS: &[&str] = &[
    "rm ",
    "rmdir",
    "mv ",
    "dd ",
    "mkfs",
    "sudo",
    "chmod",
    "chown",
    "kill",
    "pkill",
    "git push",
    "git reset",
    "git checkout",
    "git clean",
    "npm install",
    "pnpm install",
    "yarn add",
    "cargo install",
    "curl",
    "wget",
    "tee ",
    ">",
    ">>",
];

fn classify(command: &str) -> RiskLevel {
    let lower = command.to_ascii_lowercase();
    if lower.trim().is_empty() {
        return RiskLevel::High;
    }
    if HIGH_RISK_MARKERS
        .iter()
        .any(|marker| lower.contains(marker))
    {
        return RiskLevel::High;
    }
    // 管道/串行命令只看每段的首个词；任何非只读段都升到 Medium。
    let all_read_only = lower
        .split(['|', ';', '&'])
        .filter(|segment| !segment.trim().is_empty())
        .all(|segment| {
            segment
                .split_whitespace()
                .next()
                .is_some_and(|word| READ_ONLY_COMMANDS.contains(&word))
        });
    if all_read_only {
        RiskLevel::Low
    } else {
        RiskLevel::Medium
    }
}

#[cfg(test)]
#[path = "shell_test.rs"]
mod tests;
