//! MCP 传输端口与 stdio 子进程实现。
//! 负责逐行 JSON 的读写、子进程生命周期与 stderr 抽取；不负责请求关联和超时。
//! 锁顺序：stdin → child；close 先关 stdin 再 kill，读取 stdout 时不持其他锁。

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command};
use tokio::sync::Mutex;

/// 单行 MCP 消息上限；超过即判定流损坏，避免无界内存。
pub const MAX_MESSAGE_BYTES: usize = 8 * 1024 * 1024;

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

/// 传输错误；Encode 表示本地消息无法序列化，Decode 表示对端线格式损坏。
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum McpTransportError {
    #[error("mcp transport io error: {0}")]
    Io(String),
    #[error("mcp transport is closed")]
    Closed,
    #[error("mcp transport encode error: {0}")]
    Encode(String),
    #[error("mcp transport decode error: {0}")]
    Decode(String),
}

/// MCP 传输端口；同一时刻只允许一个 reader 调用 `receive`。
#[async_trait]
pub trait McpTransport: Send + Sync {
    async fn send(&self, message: Value) -> Result<(), McpTransportError>;
    async fn receive(&self) -> Result<Option<Value>, McpTransportError>;
    async fn close(&self) -> Result<(), McpTransportError>;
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

/// 通过子进程 stdin/stdout 交换逐行 JSON-RPC。
pub struct StdioTransport {
    stdin: Mutex<Option<ChildStdin>>,
    stdout: Mutex<BufReader<ChildStdout>>,
    child: Mutex<Child>,
    closed: AtomicBool,
}

impl fmt::Debug for StdioTransport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StdioTransport")
            .field("closed", &self.is_closed())
            .finish_non_exhaustive()
    }
}

impl StdioTransport {
    /// 启动 server；失败发生在 spawn 阶段时返回 Io，不留下半初始化状态。
    pub fn spawn(command: &McpServerCommand) -> Result<Self, McpTransportError> {
        let mut process = Command::new(&command.program);
        configure_environment(&mut process, command);
        process
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        if let Some(cwd) = &command.cwd {
            process.current_dir(cwd);
        }

        let mut child = process.spawn().map_err(|error| {
            McpTransportError::Io(format!(
                "failed to spawn {}: {error}",
                command.program.display()
            ))
        })?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| McpTransportError::Io("mcp server stdin was not piped".to_owned()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| McpTransportError::Io("mcp server stdout was not piped".to_owned()))?;
        if let Some(stderr) = child.stderr.take() {
            spawn_stderr_drain(stderr);
        }

        Ok(Self {
            stdin: Mutex::new(Some(stdin)),
            stdout: Mutex::new(BufReader::new(stdout)),
            child: Mutex::new(child),
            closed: AtomicBool::new(false),
        })
    }

    fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    fn mark_closed(&self) {
        self.closed.store(true, Ordering::SeqCst);
    }
}

#[async_trait]
impl McpTransport for StdioTransport {
    async fn send(&self, message: Value) -> Result<(), McpTransportError> {
        if self.is_closed() {
            return Err(McpTransportError::Closed);
        }
        let mut line = serde_json::to_vec(&message)
            .map_err(|error| McpTransportError::Encode(error.to_string()))?;
        line.push(b'\n');

        let mut guard = self.stdin.lock().await;
        let Some(stdin) = guard.as_mut() else {
            return Err(McpTransportError::Closed);
        };
        let result = async {
            stdin.write_all(&line).await?;
            stdin.flush().await
        }
        .await;
        if let Err(error) = result {
            drop(guard);
            self.mark_closed();
            return Err(McpTransportError::Io(error.to_string()));
        }
        Ok(())
    }

    async fn receive(&self) -> Result<Option<Value>, McpTransportError> {
        if self.is_closed() {
            return Ok(None);
        }
        let mut reader = self.stdout.lock().await;
        loop {
            let line = match read_line_bounded(&mut *reader).await {
                Ok(Some(line)) => line,
                Ok(None) => {
                    self.mark_closed();
                    return Ok(None);
                }
                Err(error) => {
                    self.mark_closed();
                    return Err(error);
                }
            };
            if line.iter().all(u8::is_ascii_whitespace) {
                continue;
            }
            let message = serde_json::from_slice(&line).map_err(|error| {
                self.mark_closed();
                McpTransportError::Decode(error.to_string())
            })?;
            return Ok(Some(message));
        }
    }

    async fn close(&self) -> Result<(), McpTransportError> {
        // 不因已 closed 提前返回：EOF 路径已把 closed 置位，但仍必须 wait 子进程。
        self.closed.store(true, Ordering::SeqCst);

        // 先关 stdin 让 server 看到 EOF；再 kill，避免 server 卡在读取时收不到信号。
        // writer 可能正卡在被 pipe 反压的 write_all 上：拿不到锁也不能让 close 无限等。
        let stdin = match tokio::time::timeout(Duration::from_millis(500), self.stdin.lock()).await
        {
            Ok(mut guard) => guard.take(),
            Err(_) => None,
        };
        drop(stdin);

        let mut child = self.child.lock().await;
        if let Err(error) = child.start_kill() {
            // 进程已退出是正常路径；其他错误如实上报。
            if error.kind() != std::io::ErrorKind::InvalidInput {
                return Err(McpTransportError::Io(error.to_string()));
            }
        }
        match tokio::time::timeout(Duration::from_secs(2), child.wait()).await {
            Ok(_) => Ok(()),
            Err(_) => Err(McpTransportError::Io(
                "timed out waiting for mcp server to exit".to_owned(),
            )),
        }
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

/// 读取一行，去掉换行；EOF 时返回 None。超过上限判定流损坏。
async fn read_line_bounded<R>(reader: &mut R) -> Result<Option<Vec<u8>>, McpTransportError>
where
    R: tokio::io::AsyncBufRead + Unpin,
{
    let mut line = Vec::new();
    loop {
        let (used, found_newline) = {
            let available = reader
                .fill_buf()
                .await
                .map_err(|error| McpTransportError::Io(error.to_string()))?;
            if available.is_empty() {
                if line.is_empty() {
                    return Ok(None);
                }
                return Ok(Some(line));
            }
            if let Some(position) = available.iter().position(|byte| *byte == b'\n') {
                line.extend_from_slice(&available[..position]);
                (position + 1, true)
            } else {
                line.extend_from_slice(available);
                (available.len(), false)
            }
        };
        reader.consume(used);
        if found_newline {
            return Ok(Some(line));
        }
        if line.len() > MAX_MESSAGE_BYTES {
            return Err(McpTransportError::Decode(format!(
                "mcp message exceeds {MAX_MESSAGE_BYTES} bytes"
            )));
        }
    }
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
