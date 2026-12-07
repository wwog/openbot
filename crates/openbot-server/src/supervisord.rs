//! 外部进程监督：拉起 openbot-server、健康检查、异常重启、drain/自更新。
//! SIGHUP = drain + 重启（可先替换二进制）；SIGTERM/SIGINT = drain + 退出。
//! 不实现热代码替换；更新是 drain → exit → respawn → replay。

use std::path::{Path, PathBuf};
use std::time::Duration;

use reqwest::Client;
use serde_json::json;
use tokio::process::{Child, Command};
use tokio::signal::unix::{SignalKind, signal};
use tokio::time::Instant;

/// supervisord 配置；全部可通过 env 覆盖。
#[derive(Clone)]
pub struct SupervisorConfig {
    pub child_bin: PathBuf,
    pub health_url: String,
    pub drain_url: String,
    pub admin_token: Option<String>,
    pub pid_file: Option<PathBuf>,
    pub drain_timeout_ms: u64,
    pub health_timeout_ms: u64,
    pub restart_delay_ms: u64,
}

impl std::fmt::Debug for SupervisorConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SupervisorConfig")
            .field("child_bin", &self.child_bin)
            .field("health_url", &self.health_url)
            .field("drain_url", &self.drain_url)
            .field(
                "admin_token",
                &self.admin_token.as_ref().map(|_| "<redacted>"),
            )
            .field("pid_file", &self.pid_file)
            .field("drain_timeout_ms", &self.drain_timeout_ms)
            .field("health_timeout_ms", &self.health_timeout_ms)
            .field("restart_delay_ms", &self.restart_delay_ms)
            .finish()
    }
}

impl SupervisorConfig {
    pub fn from_env() -> Result<Self, String> {
        let child_bin = std::env::var("OPENBOT_SUPERVISORD_BIN")
            .map(PathBuf::from)
            .or_else(|_| {
                std::env::current_exe()
                    .ok()
                    .and_then(|exe| exe.parent().map(|dir| dir.join("openbot-server")))
                    .ok_or_else(|| "cannot locate sibling openbot-server".to_owned())
            })?;
        if !child_bin.is_file() {
            return Err(format!(
                "supervised binary {} does not exist",
                child_bin.display()
            ));
        }
        Ok(Self {
            child_bin,
            health_url: env_or(
                "OPENBOT_SUPERVISORD_HEALTH_URL",
                "http://127.0.0.1:8787/healthz",
            ),
            drain_url: env_or(
                "OPENBOT_SUPERVISORD_DRAIN_URL",
                "http://127.0.0.1:8787/admin/drain",
            ),
            admin_token: std::env::var("OPENBOT_ADMIN_TOKEN")
                .ok()
                .filter(|token| !token.trim().is_empty()),
            pid_file: std::env::var("OPENBOT_SUPERVISORD_PID_FILE")
                .ok()
                .filter(|path| !path.trim().is_empty())
                .map(PathBuf::from),
            drain_timeout_ms: env_u64("OPENBOT_SUPERVISORD_DRAIN_TIMEOUT_MS", 5_000)?,
            health_timeout_ms: env_u64("OPENBOT_SUPERVISORD_HEALTH_TIMEOUT_MS", 15_000)?,
            restart_delay_ms: env_u64("OPENBOT_SUPERVISORD_RESTART_DELAY_MS", 500)?,
        })
    }

    fn pid_path(&self) -> Option<&Path> {
        self.pid_file.as_deref()
    }
}

fn env_or(name: &str, default: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| default.to_owned())
}

fn env_u64(name: &str, default: u64) -> Result<u64, String> {
    match std::env::var(name) {
        Ok(raw) => raw
            .parse::<u64>()
            .map_err(|_| format!("{name} must be an integer")),
        Err(_) => Ok(default),
    }
}

/// 监督循环；只在不可恢复错误时返回 Err。
pub async fn run(config: SupervisorConfig) -> Result<(), String> {
    let client = Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
        .map_err(|error| error.to_string())?;
    let mut terminate = signal(SignalKind::terminate()).map_err(|error| error.to_string())?;
    let mut interrupt = signal(SignalKind::interrupt()).map_err(|error| error.to_string())?;
    let mut hangup = signal(SignalKind::hangup()).map_err(|error| error.to_string())?;

    loop {
        let mut child = spawn_child(&config)?;
        let pid = child.id();
        write_pid(&config, pid)?;
        tracing::info!(pid = ?pid, bin = %config.child_bin.display(), "supervised child started");

        if let Err(error) = wait_healthy(&client, &config, &mut child).await {
            tracing::error!(%error, "child did not become healthy");
            drain_child(&client, &config, &mut child).await;
            remove_pid(&config);
            tokio::time::sleep(Duration::from_millis(config.restart_delay_ms)).await;
            continue;
        }
        tracing::info!(pid = ?pid, "supervised child healthy");

        enum Outcome {
            Stop,
            Update,
            Exited(std::process::ExitStatus),
        }
        let outcome = tokio::select! {
            _ = terminate.recv() => Outcome::Stop,
            _ = interrupt.recv() => Outcome::Stop,
            _ = hangup.recv() => Outcome::Update,
            status = child.wait() => Outcome::Exited(status.map_err(|error| error.to_string())?),
        };

        match outcome {
            Outcome::Stop => {
                tracing::info!("stop requested; draining child");
                drain_child(&client, &config, &mut child).await;
                remove_pid(&config);
                return Ok(());
            }
            Outcome::Update => {
                tracing::info!("update requested; draining child");
                drain_child(&client, &config, &mut child).await;
                remove_pid(&config);
                // 不 sleep：更新路径尽快拉起新二进制。
            }
            Outcome::Exited(status) => {
                tracing::warn!(%status, "supervised child exited unexpectedly");
                remove_pid(&config);
                tokio::time::sleep(Duration::from_millis(config.restart_delay_ms)).await;
            }
        }
    }
}

fn spawn_child(config: &SupervisorConfig) -> Result<Child, String> {
    Command::new(&config.child_bin)
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| format!("spawn {}: {error}", config.child_bin.display()))
}

async fn wait_healthy(
    client: &Client,
    config: &SupervisorConfig,
    child: &mut Child,
) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_millis(config.health_timeout_ms);
    loop {
        if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
            return Err(format!("child exited before healthy: {status}"));
        }
        if let Ok(response) = client.get(&config.health_url).send().await
            && response.status().is_success()
        {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(format!("health check timed out: {}", config.health_url));
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

async fn drain_child(client: &Client, config: &SupervisorConfig, child: &mut Child) {
    let mut request = client
        .post(&config.drain_url)
        .json(&json!({ "deadline_ms": config.drain_timeout_ms }));
    if let Some(token) = &config.admin_token {
        request = request.bearer_auth(token);
    }
    match request.send().await {
        Ok(response) if response.status().is_success() => {
            tracing::info!(status = %response.status(), "drain request accepted");
        }
        Ok(response) => {
            tracing::error!(status = %response.status(), "drain request rejected; terminating child");
        }
        Err(error) => {
            tracing::error!(%error, "drain request failed; terminating child");
        }
    }
    // drain ack 只表示会话已 flush；进程仍需 SIGTERM 才会退出 axum。
    send_terminate(child);
    let timeout = Duration::from_millis(config.drain_timeout_ms.saturating_add(3_000));
    if tokio::time::timeout(timeout, child.wait()).await.is_err() {
        tracing::error!("child did not exit after drain; killing");
        let _ = child.kill().await;
        let _ = child.wait().await;
    }
}

#[cfg(unix)]
fn send_terminate(child: &mut Child) {
    if let Some(pid) = child.id() {
        use nix::sys::signal::{Signal, kill};
        use nix::unistd::Pid;
        let _ = kill(Pid::from_raw(pid as i32), Signal::SIGTERM);
    }
}

#[cfg(not(unix))]
fn send_terminate(_child: &mut Child) {}

fn write_pid(config: &SupervisorConfig, pid: Option<u32>) -> Result<(), String> {
    let Some(path) = config.pid_path() else {
        return Ok(());
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let pid = pid.ok_or_else(|| "child has no pid".to_owned())?;
    std::fs::write(path, pid.to_string()).map_err(|error| error.to_string())
}

fn remove_pid(config: &SupervisorConfig) {
    if let Some(path) = config.pid_path() {
        let _ = std::fs::remove_file(path);
    }
}
