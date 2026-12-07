//! 命令沙箱：把 SecurityProfile 转成平台 sandbox 命令。
//! macOS 用 seatbelt；Linux 用 bubblewrap；其他平台或缺少后端时 fail closed。
//! 不负责路径解析和命令内容校验；exec_command 负责 workdir 边界。

use std::path::{Path, PathBuf};

use openbot_core::{SandboxMode, SecurityProfile};
use tokio::process::Command;

use crate::tool::{ToolContext, ToolError};

/// macOS seatbelt 基础策略：默认拒绝，只放行进程/信号/sysctl/pty 等运行必需项。
/// 与 codex-rs/sandboxing/src/seatbelt_base_policy.sbpl 保持同一骨架。
const MACOS_BASE_POLICY: &str = r#"(version 1)
(deny default)
(allow process-exec)
(allow process-fork)
(allow signal (target same-sandbox))
(allow process-info* (target same-sandbox))
(allow file-write-data
  (require-all
    (path "/dev/null")
    (vnode-type CHARACTER-DEVICE)))
(allow sysctl-read
  (sysctl-name "hw.activecpu")
  (sysctl-name "hw.busfrequency_compat")
  (sysctl-name "hw.byteorder")
  (sysctl-name "hw.cacheconfig")
  (sysctl-name "hw.cachelinesize_compat")
  (sysctl-name "hw.cpufamily")
  (sysctl-name "hw.cputype")
  (sysctl-name "hw.l1dcachesize_compat")
  (sysctl-name "hw.l1icachesize_compat")
  (sysctl-name "hw.l2cachesize_compat")
  (sysctl-name "hw.l3cachesize_compat")
  (sysctl-name "hw.logicalcpu")
  (sysctl-name "hw.logicalcpu_max")
  (sysctl-name "hw.machine")
  (sysctl-name "hw.model")
  (sysctl-name "hw.memsize")
  (sysctl-name "hw.ncpu")
  (sysctl-name "hw.nperflevels")
  (sysctl-name "hw.packages")
  (sysctl-name "hw.pagesize")
  (sysctl-name "hw.pagesize_compat")
  (sysctl-name "hw.physicalcpu")
  (sysctl-name "hw.physicalcpu_max")
  (sysctl-name "hw.cpufrequency")
  (sysctl-name "hw.cpufrequency_compat")
  (sysctl-name "hw.tbfrequency_compat")
  (sysctl-name "hw.vectorunit")
  (sysctl-name "machdep.cpu.brand_string")
  (sysctl-name "kern.argmax")
  (sysctl-name "kern.hostname")
  (sysctl-name "kern.maxfilesperproc")
  (sysctl-name "kern.maxproc")
  (sysctl-name "kern.osproductversion")
  (sysctl-name "kern.osrelease")
  (sysctl-name "kern.ostype")
  (sysctl-name "kern.osvariant_status")
  (sysctl-name "kern.osversion")
  (sysctl-name "kern.secure_kernel")
  (sysctl-name "kern.sysv.semmns")
  (sysctl-name "kern.usrstack64")
  (sysctl-name "kern.version")
  (sysctl-name "sysctl.proc_cputype")
  (sysctl-name "vm.loadavg")
  (sysctl-name-prefix "hw.optional.arm.")
  (sysctl-name-prefix "hw.optional.armv8_")
  (sysctl-name-prefix "hw.perflevel")
  (sysctl-name-prefix "kern.proc.pgrp.")
  (sysctl-name-prefix "kern.proc.pid.")
  (sysctl-name-prefix "net.routetable."))
(allow sysctl-write (sysctl-name "kern.grade_cputype"))
(allow iokit-open (iokit-registry-entry-class "RootDomainUserClient"))
(allow mach-lookup (global-name "com.apple.system.opendirectoryd.libinfo"))
(allow ipc-posix-sem)
; PyTorch/libomp 在 macOS 上注册 OpenMP runtime 需要共享内存。
(allow ipc-posix-shm-read-data
  ipc-posix-shm-write-create
  ipc-posix-shm-write-unlink
  (ipc-posix-name-regex #"^/__KMP_REGISTERED_LIB_[0-9]+$"))
(allow mach-lookup (global-name "com.apple.PowerManagement.control"))
(allow pseudo-tty)
(allow file-read* file-write* file-ioctl (literal "/dev/ptmx"))
(allow file-read* file-write*
  (require-all
    (regex #"^/dev/ttys[0-9]+")
    (extension "com.apple.sandbox.pty")))
(allow file-ioctl (regex #"^/dev/ttys[0-9]+"))
(allow file-read*)"#;

/// 网络开启时必须保留的平台服务；不包含任何实际出站放行。
const MACOS_NETWORK_SERVICES: &str = r#"(allow system-socket
  (require-all
    (socket-domain AF_SYSTEM)
    (socket-protocol 2)))
(allow mach-lookup
    (global-name "com.apple.bsd.dirhelper")
    (global-name "com.apple.system.opendirectoryd.membership")
    (global-name "com.apple.SecurityServer")
    (global-name "com.apple.networkd")
    (global-name "com.apple.ocspd")
    (global-name "com.apple.trustd.agent")
    (global-name "com.apple.SystemConfiguration.DNSConfiguration")
    (global-name "com.apple.SystemConfiguration.configd"))
(allow mach-lookup (global-name "com.apple.TrustEvaluationAgent"))
(allow sysctl-read (sysctl-name-regex #"^net.routetable"))"#;

/// 凭据目录默认不可读；与 codex 的 unreadable roots 保持同一意图。
const SENSITIVE_HOME_DIRS: &[&str] = &[".ssh", ".aws", ".gnupg", ".config/gh", ".netrc"];

/// 网络策略：完全断网、全网络、或只允许本机代理。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetworkMode {
    None,
    Full,
    Proxy(std::net::SocketAddr),
}

/// 构造带沙箱的 tokio Command；环境变量、cwd、kill_on_drop 统一在这里设。
pub fn sandboxed_command(
    ctx: &ToolContext,
    argv: &[String],
    cwd: &Path,
    network: NetworkMode,
    tty: bool,
) -> Result<Command, ToolError> {
    if argv.is_empty() {
        return Err(ToolError::InvalidArgs("command must be non-empty".into()));
    }
    let (program, args) = sandbox_wrap(ctx, argv, cwd, network)?;
    let mut command = Command::new(program);
    command
        .args(args)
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
    if let NetworkMode::Proxy(addr) = network {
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
    Ok(command)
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

fn sandbox_wrap(
    ctx: &ToolContext,
    argv: &[String],
    cwd: &Path,
    network: NetworkMode,
) -> Result<(String, Vec<String>), ToolError> {
    // worker 已经把 session 级授权合并进 ctx.security；这里只消费快照。
    let security = &ctx.security;
    match security.sandbox {
        SandboxMode::DangerFullAccess => Ok((argv[0].clone(), argv[1..].to_vec())),
        SandboxMode::ReadOnly | SandboxMode::WorkspaceWrite => {
            let writable = match security.sandbox {
                SandboxMode::ReadOnly => Vec::new(),
                _ => writable_roots(cwd, security),
            };
            platform_wrap(argv, cwd, &writable, network, &security.unreadable_globs)
        }
    }
}

/// cwd + 显式 roots + 临时目录；临时目录是编译/测试工具的常见需求。
fn writable_roots(cwd: &Path, security: &SecurityProfile) -> Vec<PathBuf> {
    let canonical = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    // macOS 的 /var、/tmp 是 symlink；seatbelt 匹配的是解析后的路径。
    let mut roots = vec![canonical(cwd)];
    roots.extend(
        security
            .explicit_writable_roots()
            .iter()
            .map(|root| canonical(root)),
    );
    for candidate in [
        "/tmp",
        "/private/tmp",
        "/var/folders",
        "/private/var/folders",
    ] {
        let path = PathBuf::from(candidate);
        if path.exists() {
            roots.push(canonical(&path));
        }
    }
    roots.sort();
    roots.dedup();
    roots
}

#[cfg(target_os = "macos")]
fn platform_wrap(
    argv: &[String],
    cwd: &Path,
    writable: &[PathBuf],
    network: NetworkMode,
    unreadable_globs: &[String],
) -> Result<(String, Vec<String>), ToolError> {
    let profile = macos_profile(cwd, writable, network, unreadable_globs);
    let mut args = vec!["-p".to_owned(), profile];
    for (index, root) in writable.iter().enumerate() {
        args.push(format!("-DWRITABLE_{index}={}", root.display()));
    }
    args.push("--".to_owned());
    args.extend(argv.iter().cloned());
    Ok(("/usr/bin/sandbox-exec".to_owned(), args))
}

#[cfg(target_os = "macos")]
fn macos_profile(
    cwd: &Path,
    writable: &[PathBuf],
    network: NetworkMode,
    unreadable_globs: &[String],
) -> String {
    let mut sections = vec![MACOS_BASE_POLICY.to_owned()];
    if !writable.is_empty() {
        let rules = writable
            .iter()
            .enumerate()
            .map(|(index, _)| format!("(subpath (param \"WRITABLE_{index}\"))"))
            .collect::<Vec<_>>()
            .join(" ");
        sections.push(format!("(allow file-write* {rules})"));
        // 防止被沙箱进程替换可写根本身，从而绕过下一次策略生成。
        sections.extend(writable.iter().enumerate().map(|(index, _)| {
            format!(
                "(deny file-write-unlink (require-all (literal (param \"WRITABLE_{index}\")) (vnode-type DIRECTORY)))"
            )
        }));
    }
    // F_MAKECOMPRESSED/F_TRANSFEREXTENTS 能通过只读 fd 改文件，必须显式拒绝。
    sections.push("(deny system-fcntl (fcntl-command 80 110))".to_owned());
    match network {
        NetworkMode::None => {}
        NetworkMode::Full => {
            sections.push(MACOS_NETWORK_SERVICES.to_owned());
            sections.push("(allow network-outbound)\n(allow network-inbound)".to_owned());
        }
        NetworkMode::Proxy(addr) => {
            sections.push(MACOS_NETWORK_SERVICES.to_owned());
            // 只放行到本机代理端口；DNS 和直连都被默认 deny 挡住。
            // seatbelt 的 network 地址只接受 `*` 或 `localhost`；localhost 覆盖 loopback。
            sections.push(format!(
                "(allow network-outbound (remote ip \"localhost:{}\"))",
                addr.port()
            ));
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        for relative in SENSITIVE_HOME_DIRS {
            let path = Path::new(&home).join(relative);
            if path.exists() {
                let escaped = sbpl_escape(&path.to_string_lossy());
                sections.push(format!(
                    "(deny file-read* file-write* (subpath \"{escaped}\"))"
                ));
            }
        }
    }
    // unreadable_globs 把“全盘读”收敛到具体路径；deny 优先于 allow。
    for glob in unreadable_globs {
        if let Some(regex) = glob_to_regex(glob) {
            // `#"..."` 是正则原始字符串：只转义引号，不能再把反斜杠加倍。
            let escaped = regex.replace('"', "\\\"");
            sections.push(format!(
                "(deny file-read* file-write* (regex #\"{escaped}\"))"
            ));
        }
    }
    // cwd 必须能读取；allow file-read* 已经覆盖，但保留显式规则便于审计。
    let escaped_cwd = sbpl_escape(&cwd.to_string_lossy());
    sections.push(format!("(allow file-read* (subpath \"{escaped_cwd}\"))"));
    // 关闭 XPC 服务发现，避免通过平台服务绕过文件策略；命令不需要它。
    sections.push("(deny mach-lookup (xpc-service-name-prefix \"\"))".to_owned());
    sections.join("\n")
}

#[cfg(target_os = "linux")]
fn platform_wrap(
    argv: &[String],
    cwd: &Path,
    writable: &[PathBuf],
    network: NetworkMode,
    _unreadable_globs: &[String],
) -> Result<(String, Vec<String>), ToolError> {
    if matches!(network, NetworkMode::Proxy(_)) {
        return Err(ToolError::Unavailable(
            "network allowlist proxy requires the macOS seatbelt backend; use full network or run on macOS"
                .into(),
        ));
    }
    let bwrap = ["/usr/bin/bwrap", "/bin/bwrap"]
        .into_iter()
        .find(|path| Path::new(path).exists())
        .ok_or_else(|| {
            ToolError::Unavailable(
                "linux sandbox requires bubblewrap (bwrap); set sandbox=danger_full_access to opt out"
                    .into(),
            )
        })?;
    let mut args = vec![
        // openbot 退出时不要留下孤儿进程。
        "--die-with-parent".to_owned(),
        "--ro-bind".to_owned(),
        "/".to_owned(),
        "/".to_owned(),
        "--dev".to_owned(),
        "/dev".to_owned(),
        "--proc".to_owned(),
        "/proc".to_owned(),
        "--unshare-ipc".to_owned(),
        "--unshare-user".to_owned(),
        "--unshare-uts".to_owned(),
        "--unshare-pid".to_owned(),
        "--cap-drop".to_owned(),
        "ALL".to_owned(),
        // 新会话避免继承终端/信号注入。
        "--new-session".to_owned(),
    ];
    for root in writable {
        args.push("--bind".to_owned());
        args.push(root.display().to_string());
        args.push(root.display().to_string());
    }
    if network == NetworkMode::None {
        args.push("--unshare-net".to_owned());
    }
    args.push("--".to_owned());
    args.extend(argv.iter().cloned());
    // cwd 可能被 ro-bind 覆盖；bwrap 的 --chdir 在命令前设置。
    let mut with_dir = vec!["--chdir".to_owned(), cwd.display().to_string()];
    with_dir.extend(args);
    Ok((bwrap.to_owned(), with_dir))
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn platform_wrap(
    _argv: &[String],
    _cwd: &Path,
    _writable: &[PathBuf],
    _network: NetworkMode,
    _unreadable_globs: &[String],
) -> Result<(String, Vec<String>), ToolError> {
    Err(ToolError::Unavailable(
        "no sandbox backend is available on this platform; set sandbox=danger_full_access to opt out"
            .into(),
    ))
}

#[cfg(target_os = "macos")]
fn sbpl_escape(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

/// 把 git 风格 glob 转成 seatbelt 正则。
/// 移植自 codex-rs/sandboxing/src/seatbelt.rs 的 `seatbelt_regex_for_glob`：
/// `*`/`?` 不跨目录、`**/` 可吞零或多级、支持字符类/brace/反斜杠转义；
/// 字面路径额外匹配子树（deny 目录时连内容一起拒绝）。
#[cfg(target_os = "macos")]
fn glob_to_regex(glob: &str) -> Option<String> {
    let mut pattern = glob.trim().to_owned();
    if pattern.is_empty() {
        return None;
    }
    if let Some(rest) = pattern.strip_prefix("~/") {
        let home = std::env::var("HOME").ok()?;
        pattern = format!("{home}/{rest}");
    }
    // 相对路径按“任意目录下的该名字”处理；`**/` 允许零级，含 cwd 自身。
    if !pattern.starts_with('/') && !pattern.starts_with("**/") {
        pattern = format!("**/{pattern}");
    }
    seatbelt_regex_for_glob(&pattern)
}

#[cfg(target_os = "macos")]
fn seatbelt_regex_for_glob(pattern: &str) -> Option<String> {
    use std::collections::VecDeque;

    if pattern.is_empty() {
        return None;
    }

    let mut regex = String::from("^");
    let mut chars = pattern.chars().collect::<VecDeque<_>>();
    let mut saw_glob = false;
    let mut alternate_depth = 0;

    while let Some(ch) = chars.pop_front() {
        match ch {
            '*' => {
                saw_glob = true;
                if chars.front() == Some(&'*') {
                    chars.pop_front();
                    if chars.front() == Some(&'/') {
                        chars.pop_front();
                        regex.push_str("(.*/)?");
                    } else {
                        regex.push_str(".*");
                    }
                } else {
                    regex.push_str("[^/]*");
                }
            }
            '?' => {
                saw_glob = true;
                regex.push_str("[^/]");
            }
            '\\' => {
                if let Some(escaped) = chars.pop_front() {
                    regex.push_str(&regex_lite::escape(&escaped.to_string()));
                } else {
                    regex.push_str("\\\\");
                }
            }
            '{' => {
                saw_glob = true;
                alternate_depth += 1;
                regex.push('(');
            }
            '}' if alternate_depth > 0 => {
                alternate_depth -= 1;
                regex.push(')');
            }
            ',' if alternate_depth > 0 => regex.push('|'),
            '[' => {
                saw_glob = true;
                let mut class = Vec::new();
                let mut closed = false;
                while let Some(class_ch) = chars.pop_front() {
                    if class_ch == ']' {
                        closed = true;
                        break;
                    }
                    class.push(class_ch);
                }
                if !closed {
                    regex.push_str("\\[");
                    for class_ch in class.into_iter().rev() {
                        chars.push_front(class_ch);
                    }
                    continue;
                }
                regex.push('[');
                let mut class_chars = class.into_iter();
                if let Some(first) = class_chars.next() {
                    match first {
                        '!' => regex.push('^'),
                        '^' => regex.push_str("\\^"),
                        _ => regex.push(first),
                    }
                }
                for class_ch in class_chars {
                    match class_ch {
                        '\\' => regex.push_str("\\\\"),
                        _ => regex.push(class_ch),
                    }
                }
                regex.push(']');
            }
            ']' => {
                saw_glob = true;
                regex.push_str("\\]");
            }
            _ => regex.push_str(&regex_lite::escape(&ch.to_string())),
        }
    }

    for _ in 0..alternate_depth {
        regex.push(')');
    }
    if !saw_glob {
        regex.push_str("(/.*)?");
    }
    regex.push('$');
    Some(regex)
}

/// 只允许 cwd 内的相对路径；absolute 和 `..` 直接拒绝。
pub fn resolve_workdir(cwd: &Path, workdir: Option<&str>) -> Result<PathBuf, ToolError> {
    use std::path::Component;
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

#[cfg(test)]
#[path = "security_test.rs"]
mod tests;
