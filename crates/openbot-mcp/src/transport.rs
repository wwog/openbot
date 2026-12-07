//! MCP stdio 进程启动：环境白名单、stderr 抽取、子进程生命周期。
//! 负责把 `McpServerCommand` 变成 rmcp 的 `Transport`；不负责 JSON-RPC 关联或 MCP 方法语义。
//! 协议 framing 与行上限由 rmcp 的 `AsyncRwTransport` 负责（16 MiB 有界）。

use std::collections::BTreeMap;
use std::fmt;
use std::future::Future;
use std::path::PathBuf;
use std::process::Stdio;

use rmcp::service::{RoleClient, RxJsonRpcMessage, TxJsonRpcMessage};
use rmcp::transport::{TokioChildProcess, Transport};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{ChildStderr, Command};

/// 子进程默认继承的父环境；provider/MCP 密钥不在其中。
#[cfg(not(windows))]
const DEFAULT_INHERITED_ENV: &[&str] = &[
    "__CF_USER_TEXT_ENCODING",
    "HOME",
    "LANG",
    "LC_ALL",
    "LOGNAME",
    "PATH",
    "SHELL",
    "TERM",
    "TMPDIR",
    "TZ",
    "USER",
];

#[cfg(windows)]
const DEFAULT_INHERITED_ENV: &[&str] = &[
    "APPDATA",
    "COMSPEC",
    "HOMEDRIVE",
    "HOMEPATH",
    "LOCALAPPDATA",
    "NUMBER_OF_PROCESSORS",
    "OS",
    "PATH",
    "PATHEXT",
    "PROCESSOR_ARCHITECTURE",
    "PROGRAMDATA",
    "PROGRAMFILES",
    "SYSTEMDRIVE",
    "SYSTEMROOT",
    "TEMP",
    "TMP",
    "USERNAME",
    "USERPROFILE",
    "WINDIR",
];

/// 传输错误；只覆盖本地启动失败。协议错误由 rmcp 的 transport/service 错误承载。
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum McpTransportError {
    #[error("mcp transport io error: {0}")]
    Io(String),
}

/// stdio server 启动配置；`Debug` 不打印 env 值，避免密钥进日志。
/// 子进程默认只继承 PATH/HOME 等基础变量；API token 必须显式 `with_env`，
/// 不能依赖父进程环境，否则 MCP server 会拿到 provider 密钥。
#[derive(Clone, PartialEq, Eq)]
pub struct McpServerCommand {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub cwd: Option<PathBuf>,
}

impl McpServerCommand {
    #[must_use]
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
            env: BTreeMap::new(),
            cwd: None,
        }
    }

    #[must_use]
    pub fn with_args(mut self, args: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.args = args.into_iter().map(Into::into).collect();
        self
    }

    #[must_use]
    pub fn with_env(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.env.insert(key.into(), value.into());
        self
    }

    #[must_use]
    pub fn with_cwd(mut self, cwd: impl Into<PathBuf>) -> Self {
        self.cwd = Some(cwd.into());
        self
    }
}

impl fmt::Debug for McpServerCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("McpServerCommand")
            .field("program", &self.program)
            .field("args", &self.args)
            .field("env_keys", &self.env.keys().collect::<Vec<_>>())
            .field("cwd", &self.cwd)
            .finish()
    }
}

/// rmcp stdio transport 的本地启动封装。
/// 只额外做三件事：环境白名单、stderr 抽取、显式错误信息；消息编解码全部交给 rmcp。
pub struct StdioTransport {
    inner: TokioChildProcess,
}

impl fmt::Debug for StdioTransport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StdioTransport")
            .field("pid", &self.inner.id())
            .finish_non_exhaustive()
    }
}

impl StdioTransport {
    /// 启动 server；失败发生在 spawn 阶段时返回 Io，不留下半初始化状态。
    pub fn spawn(command: &McpServerCommand) -> Result<Self, McpTransportError> {
        let mut process = Command::new(&command.program);
        configure_environment(&mut process, command);
        if let Some(cwd) = &command.cwd {
            process.current_dir(cwd);
        }

        let (inner, stderr) = TokioChildProcess::builder(process)
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| {
                McpTransportError::Io(format!(
                    "failed to spawn {}: {error}",
                    command.program.display()
                ))
            })?;
        if let Some(stderr) = stderr {
            spawn_stderr_drain(stderr);
        }
        Ok(Self { inner })
    }
}

impl Transport<RoleClient> for StdioTransport {
    type Error = std::io::Error;

    fn send(
        &mut self,
        item: TxJsonRpcMessage<RoleClient>,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send + 'static {
        self.inner.send(item)
    }

    fn receive(&mut self) -> impl Future<Output = Option<RxJsonRpcMessage<RoleClient>>> + Send {
        self.inner.receive()
    }

    fn close(&mut self) -> impl Future<Output = Result<(), Self::Error>> + Send {
        self.inner.close()
    }
}

/// 环境白名单：先 clear，再继承基础变量，最后叠加显式配置。
fn configure_environment(process: &mut Command, command: &McpServerCommand) {
    process.env_clear().args(&command.args);
    for name in DEFAULT_INHERITED_ENV {
        if let Some(value) = std::env::var_os(name) {
            process.env(name, value);
        }
    }
    process.envs(&command.env);
}

/// 持续抽取 stderr，避免管道写满阻塞 server；只进 debug 日志。
fn spawn_stderr_drain(stderr: ChildStderr) {
    tokio::spawn(async move {
        let mut reader = BufReader::new(stderr);
        let mut buffer = Vec::new();
        loop {
            buffer.clear();
            match reader.read_until(b'\n', &mut buffer).await {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    let text = String::from_utf8_lossy(&buffer);
                    let text = text.trim_end();
                    if !text.is_empty() {
                        tracing::debug!(target: "openbot_mcp", stderr = text, "mcp server stderr");
                    }
                }
            }
        }
    });
}

#[cfg(test)]
#[path = "transport_test.rs"]
mod tests;
