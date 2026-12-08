//! Linux 沙箱后端：bubblewrap 负责文件系统/命名空间，helper 负责 seccomp。
//! 负责：bwrap argv、不可读路径 mask、helper 定位、拒绝信号识别。
//! 不负责：进程 rlimit/env（exec_command）、网络 allowlist 代理（Linux 暂不支持）。
//! 与 codex-rs 的 linux-sandbox 相比，策略输入改成 OpenBot 的 SecurityProfile；隔离原语一致。

// 非 Linux 构建只保留 argv 构造与策略编码供单测；运行时一律 fail closed。
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

use std::path::{Path, PathBuf};

use openbot_core::{
    SandboxAvailability, SandboxCommand, SandboxError, SandboxMode, SandboxRequest, SandboxType,
    SecurityProfile,
};

/// helper 的稳定文件名；与 `[[bin]]` 一致。
pub const LINUX_SANDBOX_HELPER: &str = "openbot-linux-sandbox";

/// 平台后端标识。
#[must_use]
pub fn backend() -> SandboxType {
    SandboxType::LinuxBwrap
}

/// bubblewrap 与 helper 的可用性；runner 在启动前用它给出明确状态。
#[must_use]
pub fn availability() -> SandboxAvailability {
    #[cfg(target_os = "linux")]
    {
        if let Some(path) = find_bwrap() {
            return SandboxAvailability {
                backend: backend(),
                available: true,
                reason: Some(format!("bubblewrap: {}", path.display())),
            };
        }
        match find_helper() {
            Some(path) => SandboxAvailability {
                backend: backend(),
                available: true,
                reason: Some(format!(
                    "bubblewrap missing; Landlock helper fallback: {}",
                    path.display()
                )),
            },
            None => SandboxAvailability {
                backend: backend(),
                available: false,
                reason: Some(
                    "install bubblewrap (bwrap) or provide openbot-linux-sandbox for the Landlock fallback"
                        .into(),
                ),
            },
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        SandboxAvailability {
            backend: backend(),
            available: false,
            reason: Some("linux sandbox is only available on Linux".into()),
        }
    }
}

/// 包装命令；bwrap 优先，缺失时退到 Landlock/seccomp helper。
pub fn prepare(request: &SandboxRequest<'_>) -> Result<SandboxCommand, SandboxError> {
    let program = request.program()?;
    if request.policy.sandbox == SandboxMode::DangerFullAccess {
        return Ok(SandboxCommand {
            backend: SandboxType::None,
            program: program.to_owned(),
            args: request.argv[1..].to_vec(),
            env: Vec::new(),
        });
    }
    if request.network.proxy_addr().is_some() {
        return Err(SandboxError::Unavailable(
            "network allowlist on Linux requires a proxy bridge that is not implemented; \
             use full network or run on macOS"
                .into(),
        ));
    }
    #[cfg(not(target_os = "linux"))]
    {
        Err(SandboxError::Unavailable(
            "linux sandbox is only available on Linux".into(),
        ))
    }
    #[cfg(target_os = "linux")]
    {
        let cwd = normalized(request.cwd);
        let writable = writable_roots(&cwd, request.policy);
        if let Some(bwrap) = find_bwrap() {
            let mut args = build_bwrap_args(request, &cwd, &writable);
            // 在 bwrap 内部再跑 helper 收紧 syscall；helper 必须对沙箱可见。
            if let Some(helper) = find_helper() {
                // bwrap 已建立文件系统边界；helper 只补 seccomp。
                let policy = HelperPolicy::from_request(request, &writable, false);
                let encoded = policy.encode()?;
                let mut inner = vec![
                    helper.to_string_lossy().to_string(),
                    "--policy".to_owned(),
                    encoded,
                    "--".to_owned(),
                ];
                inner.extend(request.argv.iter().cloned());
                // 把原命令替换成 helper 包装；bwrap 参数以 "--" 结尾。
                let split = args
                    .iter()
                    .position(|arg| arg == "--")
                    .unwrap_or(args.len());
                args.truncate(split + 1);
                args.extend(inner);
            }
            return Ok(SandboxCommand {
                backend: backend(),
                program: bwrap.to_string_lossy().to_string(),
                args,
                env: Vec::new(),
            });
        }
        let helper = find_helper().ok_or_else(|| {
            SandboxError::Unavailable(
                "linux sandbox requires bubblewrap (bwrap) or the openbot-linux-sandbox helper; \
                 set sandbox=danger_full_access to opt out"
                    .into(),
            )
        })?;
        let policy = HelperPolicy::from_request(request, &writable, true);
        let encoded = policy.encode()?;
        let mut args = vec!["--policy".to_owned(), encoded, "--".to_owned()];
        args.extend(request.argv.iter().cloned());
        Ok(SandboxCommand {
            backend: backend(),
            program: helper.to_string_lossy().to_string(),
            args,
            env: Vec::new(),
        })
    }
}

/// helper 的 JSON 策略；只描述隔离需求，不携带密钥。
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct HelperPolicy {
    /// 是否应用 Landlock 文件系统规则；bwrap 内为 false。
    pub landlock: bool,
    /// 完全断网时安装 seccomp deny；bwrap 模式下由 netns 承担。
    pub seccomp_network: bool,
    /// 可写根；仅在 landlock=true 时生效。
    pub writable_roots: Vec<PathBuf>,
}

impl HelperPolicy {
    fn from_request(request: &SandboxRequest<'_>, writable: &[PathBuf], landlock: bool) -> Self {
        Self {
            landlock,
            seccomp_network: request.network.is_disabled(),
            writable_roots: writable.to_vec(),
        }
    }

    fn encode(&self) -> Result<String, SandboxError> {
        serde_json::to_string(self)
            .map_err(|error| SandboxError::Prepare(format!("encode linux policy: {error}")))
    }
}

fn build_bwrap_args(request: &SandboxRequest<'_>, cwd: &Path, writable: &[PathBuf]) -> Vec<String> {
    let mut args = vec![
        "--die-with-parent".to_owned(),
        "--new-session".to_owned(),
        "--unshare-user".to_owned(),
        "--unshare-ipc".to_owned(),
        "--unshare-uts".to_owned(),
        "--unshare-pid".to_owned(),
        "--cap-drop".to_owned(),
        "ALL".to_owned(),
        "--ro-bind".to_owned(),
        "/".to_owned(),
        "/".to_owned(),
        "--dev".to_owned(),
        "/dev".to_owned(),
        "--proc".to_owned(),
        "/proc".to_owned(),
        "--chdir".to_owned(),
        cwd.to_string_lossy().to_string(),
    ];
    // 只读根之上按路径重新 bind；/tmp 等临时目录默认也在 writable 列表。
    for root in writable {
        let path = root.to_string_lossy().to_string();
        args.push("--bind".to_owned());
        args.push(path.clone());
        args.push(path);
    }
    if request.network.is_disabled() {
        args.push("--unshare-net".to_owned());
    }
    // 不可读路径用 tmpfs/空设备 mask；bwrap 的挂载顺序保证后加的 mask 生效。
    for masked in expand_unreadable(&request.policy.unreadable_globs, cwd) {
        let path = masked.to_string_lossy().to_string();
        if masked.is_dir() {
            args.push("--tmpfs".to_owned());
            args.push(path);
        } else {
            args.push("--ro-bind".to_owned());
            args.push("/dev/null".to_owned());
            args.push(path);
        }
    }
    args.push("--".to_owned());
    args.extend(request.argv.iter().cloned());
    args
}

/// 只读根 + cwd + 显式 roots + 临时目录；排序去重保证 argv 稳定。
fn writable_roots(cwd: &Path, policy: &SecurityProfile) -> Vec<PathBuf> {
    let mut roots = vec![cwd.to_path_buf()];
    roots.extend(
        policy
            .explicit_writable_roots()
            .iter()
            .map(|root| normalized(root)),
    );
    for candidate in ["/tmp", "/var/tmp", "/dev/shm"] {
        let path = PathBuf::from(candidate);
        if path.exists() {
            roots.push(normalized(&path));
        }
    }
    roots.sort();
    roots.dedup();
    roots
}

/// 展开 unreadable glocs；上限防止恶意模式扫描整盘。
fn expand_unreadable(globs: &[String], cwd: &Path) -> Vec<PathBuf> {
    const MAX_MATCHES: usize = 1024;
    let mut matches = Vec::new();
    for pattern in globs {
        let pattern = if let Some(rest) = pattern.strip_prefix("~/") {
            match std::env::var("HOME") {
                Ok(home) => format!("{home}/{rest}"),
                Err(_) => continue,
            }
        } else if Path::new(pattern).is_absolute() {
            pattern.clone()
        } else {
            // 相对 glob 以命令 cwd 为基准，而不是 server 进程 cwd。
            cwd.join(pattern).to_string_lossy().into_owned()
        };
        let Ok(paths) = glob::glob(&pattern) else {
            continue;
        };
        for path in paths.flatten().take(MAX_MATCHES) {
            if path.exists() {
                matches.push(normalized(&path));
            }
            if matches.len() >= MAX_MATCHES {
                break;
            }
        }
        if matches.len() >= MAX_MATCHES {
            break;
        }
    }
    matches.sort();
    matches.dedup();
    matches
}

fn normalized(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

fn find_bwrap() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("OPENBOT_BWRAP") {
        let path = PathBuf::from(path);
        return path.is_file().then(|| path.canonicalize().unwrap_or(path));
    }
    for candidate in ["/usr/bin/bwrap", "/bin/bwrap"] {
        let path = PathBuf::from(candidate);
        if path.is_file() {
            return Some(path);
        }
    }
    search_path("bwrap")
}

/// 优先显式 env，其次当前可执行文件同目录，最后 PATH。
fn find_helper() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("OPENBOT_LINUX_SANDBOX") {
        let path = PathBuf::from(path);
        return path.is_file().then(|| path.canonicalize().unwrap_or(path));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let candidate = dir.join(LINUX_SANDBOX_HELPER);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    search_path(LINUX_SANDBOX_HELPER)
}

fn search_path(program: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(program))
        .find(|candidate| candidate.is_file())
        .map(|candidate| candidate.canonicalize().unwrap_or(candidate))
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
