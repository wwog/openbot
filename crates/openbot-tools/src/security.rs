//! 命令沙箱：把 SecurityProfile 交给平台 crate，返回可 spawn 的 tokio Command。
//! 负责：选择平台后端、统一 env/cwd/rlimit、提权开关；不负责路径边界和命令内容校验。
//! 平台实现见 openbot-sandbox-{mac,linux,win}；本文件不复制策略文本。

use std::path::{Path, PathBuf};

use openbot_core::{
    SandboxError, SandboxNetwork, SandboxRequest, SandboxType, SecurityProfile,
    resolve_workdir as core_resolve_workdir,
};
use tokio::process::Command;

use crate::tool::{ToolContext, ToolError};

#[cfg(target_os = "linux")]
use openbot_sandbox_linux as platform;
#[cfg(target_os = "macos")]
use openbot_sandbox_mac as platform;
#[cfg(target_os = "windows")]
use openbot_sandbox_win as platform;

/// 包装结果：命令与后端标识；后端用于把拒绝/降级暴露给 UI。
pub struct SandboxedCommand {
    pub command: Command,
    pub backend: SandboxType,
}

/// 构造带沙箱的 tokio Command；env 白名单、cwd、kill_on_drop 统一在这里设。
pub fn sandboxed_command(
    ctx: &ToolContext,
    argv: &[String],
    cwd: &Path,
    network: SandboxNetwork,
    tty: bool,
) -> Result<SandboxedCommand, ToolError> {
    if argv.is_empty() {
        return Err(ToolError::InvalidArgs("command must be non-empty".into()));
    }
    // worker 已经把 session 级授权合并进 ctx.security；这里只消费快照。
    let request = SandboxRequest {
        argv,
        cwd,
        policy: &ctx.security,
        network,
        tty,
    };
    let plan = prepare(&request)?;
    let mut command = Command::new(&plan.program);
    command
        .args(&plan.args)
        .current_dir(cwd)
        .env_clear()
        .env(
            "PATH",
            std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin:/usr/sbin:/sbin".into()),
        )
        .env("HOME", std::env::var("HOME").unwrap_or_default())
        .env("LANG", std::env::var("LANG").unwrap_or_else(|_| "C".into()))
        .env(
            "TERM",
            std::env::var("TERM").unwrap_or_else(|_| "dumb".into()),
        )
        .env("USER", std::env::var("USER").unwrap_or_default())
        .env("LOGNAME", std::env::var("LOGNAME").unwrap_or_default())
        .env(
            "SHELL",
            std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into()),
        )
        .env(
            "TMPDIR",
            std::env::var("TMPDIR").unwrap_or_else(|_| "/tmp".into()),
        )
        // stdio 由 exec_command 决定（PTY 或 pipes）。
        .kill_on_drop(true);
    // Windows 进程/助手加载 DLL 依赖这些变量；缺失会导致 CreateProcess 直接失败。
    #[cfg(windows)]
    for key in [
        "SYSTEMROOT",
        "SystemRoot",
        "WINDIR",
        "COMSPEC",
        "PATHEXT",
        "USERPROFILE",
        "APPDATA",
        "LOCALAPPDATA",
        "TEMP",
        "TMP",
    ] {
        if let Ok(value) = std::env::var(key) {
            command.env(key, value);
        }
    }
    for (key, value) in &plan.env {
        command.env(key, value);
    }
    if let SandboxNetwork::Proxy(addr) = network {
        let url = format!("http://localhost:{}", addr.port());
        // 大小写都要设置；NO_PROXY 清空，避免绕过 allowlist。
        for key in [
            "HTTP_PROXY",
            "HTTPS_PROXY",
            "ALL_PROXY",
            "http_proxy",
            "https_proxy",
            "all_proxy",
        ] {
            command.env(key, &url);
        }
        command.env("NO_PROXY", "").env("no_proxy", "");
    }
    apply_process_limits(&mut command, ctx, tty);
    Ok(SandboxedCommand {
        command,
        backend: plan.backend,
    })
}

/// 后端选择；`DangerFullAccess` 在平台 crate 里已经变成 passthrough。
pub fn prepare(request: &SandboxRequest<'_>) -> Result<openbot_core::SandboxCommand, ToolError> {
    if request.policy.sandbox == openbot_core::SandboxMode::DangerFullAccess {
        return Ok(openbot_core::SandboxCommand {
            backend: SandboxType::None,
            program: request
                .argv
                .first()
                .cloned()
                .ok_or_else(|| ToolError::InvalidArgs("command must be non-empty".into()))?,
            args: request.argv[1..].to_vec(),
            env: Vec::new(),
        });
    }
    #[cfg(target_os = "windows")]
    let prepared = platform::prepare(request, windows_level());
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    let prepared = platform::prepare(request);
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    let prepared: Result<openbot_core::SandboxCommand, SandboxError> = Err(
        SandboxError::Unavailable("no sandbox backend is available on this platform".into()),
    );
    prepared.map_err(|error| map_sandbox_error(error, request.policy))
}

fn map_sandbox_error(error: SandboxError, policy: &SecurityProfile) -> ToolError {
    let hint = if policy.sandbox == openbot_core::SandboxMode::DangerFullAccess {
        String::new()
    } else {
        "; set sandbox=danger_full_access to opt out".to_string()
    };
    match error {
        SandboxError::InvalidRequest(message) | SandboxError::PathRejected(message) => {
            ToolError::InvalidArgs(message)
        }
        SandboxError::Unavailable(message) | SandboxError::Prepare(message) => {
            ToolError::Unavailable(format!("{message}{hint}"))
        }
    }
}

/// Windows 隔离级别；默认 MXC，未启用 feature/系统不支持时由 crate 退到 elevated。
#[cfg(target_os = "windows")]
pub fn windows_level() -> platform::WindowsSandboxLevel {
    std::env::var("OPENBOT_WINDOWS_SANDBOX")
        .ok()
        .and_then(|value| platform::WindowsSandboxLevel::parse(&value))
        .unwrap_or_default()
}

/// 只允许 cwd 内的相对路径；absolute 和 `..` 直接拒绝。
pub fn resolve_workdir(cwd: &Path, workdir: Option<&str>) -> Result<PathBuf, ToolError> {
    core_resolve_workdir(cwd, workdir).map_err(|error| ToolError::InvalidArgs(error.to_string()))
}

/// setsid + rlimit；在 fork 后、exec 前执行。
#[cfg(unix)]
fn apply_process_limits(command: &mut Command, ctx: &ToolContext, tty: bool) {
    let security = ctx.security.clone();
    // SAFETY: pre_exec 闭包只调用异步信号安全的 libc 原语（setsid/setpgid/ioctl/setrlimit）。
    unsafe {
        command.pre_exec(move || {
            if libc::setsid() == -1 {
                // 已经是进程组 leader 时 setsid 会失败；退回到 setpgid 保证组可回收。
                let _ = libc::setpgid(0, 0);
            }
            if tty {
                // stdin 是 PTY slave；把它设为控制终端，交互式程序才能正常工作。
                let _ = libc::ioctl(0, libc::TIOCSCTTY as _, 0);
            }
            set_limit(libc::RLIMIT_CPU, security.cpu_seconds);
            set_limit(
                libc::RLIMIT_AS,
                security.max_memory_mb.saturating_mul(1024 * 1024),
            );
            set_limit(libc::RLIMIT_NPROC, security.max_processes);
            Ok(())
        });
    }
}

#[cfg(unix)]
fn set_limit(resource: libc::c_int, value: u64) {
    if value == 0 {
        return;
    }
    let limit = libc::rlimit {
        rlim_cur: value as libc::rlim_t,
        rlim_max: value as libc::rlim_t,
    };
    // SAFETY: rlimit 指针指向栈上有效结构；失败时保留默认限制。
    unsafe {
        let _ = libc::setrlimit(resource, &limit);
    }
}

#[cfg(not(unix))]
fn apply_process_limits(_command: &mut Command, _ctx: &ToolContext, _tty: bool) {}

#[cfg(test)]
#[path = "security_test.rs"]
mod tests;
