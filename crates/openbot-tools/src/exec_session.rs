//! exec 进程会话：registry、输出缓冲、增量读取与 yield 等待。
//! 只服务 exec_command/write_stdin；不定义工具 schema，也不做审批。
//! session_id 以调用方 scope 为命名空间，跨会话不可猜中/不可续接。

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use tokio::io::AsyncReadExt;
use tokio::process::Child;
use tokio::sync::{Mutex as AsyncMutex, Notify};

use crate::head_tail::HeadTailBuffer;
use crate::tool::ToolError;

const MAX_SESSIONS: usize = 64;

/// 进程输出缓冲；pending 只保存尚未返回给模型的增量。
struct OutputBuffer {
    pending: HeadTailBuffer,
    total_bytes: u64,
    truncated: bool,
}

/// 一个仍在运行（或已退出待轮询）的进程会话。
pub(crate) type SessionStdin = Box<dyn tokio::io::AsyncWrite + Unpin + Send>;

pub(crate) struct ExecSession {
    pub(crate) id: u64,
    pub(crate) child: Mutex<Child>,
    pub(crate) stdin: AsyncMutex<Option<SessionStdin>>,
    output: Mutex<OutputBuffer>,
    started: Instant,
    readers: AtomicUsize,
    drained: Notify,
    /// 会话存活期间必须保持代理；Drop 时自动取消。
    _network: Option<crate::net_proxy::NetworkProxy>,
    /// 启动时使用的沙箱后端；write_stdin 的拒绝提示需要它。
    pub(crate) backend: openbot_core::SandboxType,
}

impl ExecSession {
    pub(crate) fn new(
        child: Child,
        stdin: Option<SessionStdin>,
        max_bytes: usize,
        network: Option<crate::net_proxy::NetworkProxy>,
        backend: openbot_core::SandboxType,
    ) -> Self {
        Self {
            id: next_session_id(),
            child: Mutex::new(child),
            stdin: AsyncMutex::new(stdin),
            output: Mutex::new(OutputBuffer {
                pending: HeadTailBuffer::new(max_bytes),
                total_bytes: 0,
                truncated: false,
            }),
            started: Instant::now(),
            readers: AtomicUsize::new(0),
            drained: Notify::new(),
            _network: network,
            backend,
        }
    }

    /// 等待 stdout/stderr reader 退出；进程退出后最多等 `grace`，避免固定 sleep。
    pub(crate) async fn drain_readers(&self, grace: Duration) {
        if self.readers.load(Ordering::Acquire) == 0 {
            return;
        }
        let notified = self.drained.notified();
        if self.readers.load(Ordering::Acquire) == 0 {
            return;
        }
        let _ = tokio::time::timeout(grace, notified).await;
    }

    pub(crate) fn take_output(&self) -> (String, bool, u64) {
        let mut output = self.output.lock().expect("output buffer poisoned");
        let text = output.pending.take();
        (text, output.truncated, output.total_bytes)
    }

    pub(crate) fn wall_time(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }
}

impl Drop for ExecSession {
    fn drop(&mut self) {
        let Ok(mut child) = self.child.lock() else {
            return;
        };
        // 已退出的进程不再 kill，避免 pid 复用误伤。
        if matches!(child.try_wait(), Ok(None)) {
            kill_child_tree(&mut child);
        }
    }
}

/// 杀掉整个进程组；命令在 pre_exec 里已经 setsid/setpgid。
pub(crate) fn kill_tree(session: &ExecSession) {
    let Ok(mut child) = session.child.lock() else {
        return;
    };
    kill_child_tree(&mut child);
}

fn kill_child_tree(child: &mut Child) {
    #[cfg(unix)]
    if let Some(pid) = child.id() {
        // SAFETY: kill 只接受进程组 id 和信号，不会解引用内存。
        unsafe {
            libc::kill(-(pid as i32), libc::SIGKILL);
        }
    }
    let _ = child.start_kill();
}

pub(crate) enum WaitOutcome {
    Exited(std::process::ExitStatus),
    Running,
    Cancelled,
}

type SessionRegistry = Arc<AsyncMutex<HashMap<String, Arc<ExecSession>>>>;

fn registry() -> &'static SessionRegistry {
    static REGISTRY: OnceLock<SessionRegistry> = OnceLock::new();
    REGISTRY.get_or_init(|| Arc::new(AsyncMutex::new(HashMap::new())))
}

fn session_key(scope: &str, id: u64) -> String {
    format!("{scope}:{id}")
}

fn next_session_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// 登记运行中的会话；超过上限时淘汰最老的 key。
pub(crate) async fn register(scope: &str, session: Arc<ExecSession>) {
    let mut sessions = registry().lock().await;
    prune_sessions(&mut sessions);
    sessions.insert(session_key(scope, session.id), session);
}

/// 只返回同一 scope 下的会话。
pub(crate) async fn get(scope: &str, id: u64) -> Option<Arc<ExecSession>> {
    registry()
        .lock()
        .await
        .get(&session_key(scope, id))
        .cloned()
}

pub(crate) async fn remove(scope: &str, id: u64) {
    registry().lock().await.remove(&session_key(scope, id));
}

/// 等待进程退出或 yield 到期；取消令牌优先。
pub(crate) async fn wait_for_output(
    session: &Arc<ExecSession>,
    yield_ms: u64,
    cancel: tokio_util::sync::CancellationToken,
) -> Result<WaitOutcome, ToolError> {
    let deadline = Instant::now() + Duration::from_millis(yield_ms);
    loop {
        if cancel.is_cancelled() {
            return Ok(WaitOutcome::Cancelled);
        }
        if let Some(status) = session
            .child
            .lock()
            .expect("child poisoned")
            .try_wait()
            .map_err(|error| ToolError::Internal(error.to_string()))?
        {
            return Ok(WaitOutcome::Exited(status));
        }
        if Instant::now() >= deadline {
            return Ok(WaitOutcome::Running);
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

/// 读取 stdout/stderr 到会话缓冲；stderr 在行首加标记。
pub(crate) fn spawn_reader<R>(mut reader: R, session: Arc<ExecSession>, is_stderr: bool)
where
    R: tokio::io::AsyncRead + Unpin + Send + 'static,
{
    session.readers.fetch_add(1, Ordering::AcqRel);
    tokio::spawn(async move {
        let mut buffer = [0_u8; 8 * 1024];
        let mut pending = Vec::new();
        let mut at_line_start = true;
        loop {
            let read = match reader.read(&mut buffer).await {
                Ok(0) | Err(_) => break,
                Ok(read) => read,
            };
            pending.extend_from_slice(&buffer[..read]);
            let text = take_valid_utf8(&mut pending);
            let mut output = session.output.lock().expect("output buffer poisoned");
            output.total_bytes = output
                .total_bytes
                .saturating_add(u64::try_from(read).unwrap_or(u64::MAX));
            if is_stderr && at_line_start {
                push_bounded(&mut output, "[stderr]\n");
            }
            if !text.is_empty() {
                at_line_start = text.ends_with('\n');
            }
            push_bounded(&mut output, &text);
        }
        if session.readers.fetch_sub(1, Ordering::AcqRel) == 1 {
            session.drained.notify_waiters();
        }
    });
}

/// 只交付完整 UTF-8；跨 read 边界的不完整多字节序列留到下一轮。
fn take_valid_utf8(pending: &mut Vec<u8>) -> String {
    match std::str::from_utf8(pending) {
        Ok(text) => {
            let text = text.to_owned();
            pending.clear();
            text
        }
        Err(error) => {
            let valid_up_to = error.valid_up_to();
            let text = String::from_utf8_lossy(&pending[..valid_up_to]).into_owned();
            pending.drain(..valid_up_to);
            text
        }
    }
}

fn push_bounded(output: &mut OutputBuffer, text: &str) {
    output.pending.push_str(text);
    if output.pending.omitted_bytes() > 0 {
        output.truncated = true;
    }
}

fn prune_sessions(sessions: &mut HashMap<String, Arc<ExecSession>>) {
    if sessions.len() < MAX_SESSIONS {
        return;
    }
    let mut ids = sessions
        .iter()
        .map(|(id, session)| (session.started, id.clone()))
        .collect::<Vec<_>>();
    ids.sort();
    ids.truncate(sessions.len() - MAX_SESSIONS + 1);
    let victims = ids.into_iter().map(|(_, id)| id).collect::<Vec<_>>();
    for id in victims {
        if let Some(session) = sessions.remove(&id) {
            kill_tree(&session);
        }
    }
}

#[cfg(test)]
#[path = "exec_session_test.rs"]
mod tests;
