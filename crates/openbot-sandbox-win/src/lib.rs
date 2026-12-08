//! Windows 沙箱后端：MXC 进程容器优先，AppContainer/elevated 兜底。
//! 负责：后端选择、启动策略编码、助手进程入口、可用性探测。
//! 不负责：PTY 实现、网络代理 allowlist（Windows 只支持全网络/断网）、命令解析。
//! MXC 依赖随 feature `mxc` 编译；未启用或系统不支持时自动退到 AppContainer。
//! 嵌入方 main 必须把 `maybe_run_helper(&args)` 放在 CLI 解析前；否则 helper 自调用不会分流。

// 非 Windows 构建只保留策略/命令行辅助函数供单测；运行时一律 fail closed。
#![cfg_attr(not(target_os = "windows"), allow(dead_code))]

use std::path::{Path, PathBuf};

use openbot_core::{
    SandboxAvailability, SandboxCommand, SandboxError, SandboxMode, SandboxRequest, SandboxType,
    SecurityProfile,
};

mod policy;

pub use policy::WindowsSandboxPolicy;

/// 助手入口参数；主程序在解析 CLI 前检查它。
pub const WINDOWS_SANDBOX_ARG: &str = "--openbot-windows-sandbox";

/// 助手策略环境变量；用 env 传递避免命令行转义与长度问题。
pub const WINDOWS_SANDBOX_POLICY_ENV: &str = "OPENBOT_WINDOWS_SANDBOX_POLICY";

/// Windows 隔离级别；与 codex 的 WindowsSandboxLevel 对齐。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowsSandboxLevel {
    /// 首选：MXC ProcessContainer。
    #[default]
    Mxc,
    /// 后备：每命令 AppContainer + 最小特权 token。
    Elevated,
    /// 显式关闭；等价 danger_full_access。
    Disabled,
}

impl WindowsSandboxLevel {
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "mxc" => Some(Self::Mxc),
            "elevated" => Some(Self::Elevated),
            "disabled" | "none" | "off" => Some(Self::Disabled),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mxc => "mxc",
            Self::Elevated => "elevated",
            Self::Disabled => "disabled",
        }
    }

    /// 请求的隔离偏好；MXC 不可用时可降级为 Elevated。
    #[must_use]
    pub fn backend(self) -> SandboxType {
        match self {
            Self::Mxc => SandboxType::WindowsMxc,
            Self::Elevated => SandboxType::WindowsElevated,
            Self::Disabled => SandboxType::None,
        }
    }
}

/// 后端探测；MXC feature/系统不可用时报告 elevated 兜底。
#[must_use]
pub fn availability(level: WindowsSandboxLevel) -> SandboxAvailability {
    if level == WindowsSandboxLevel::Disabled {
        return SandboxAvailability {
            backend: SandboxType::None,
            available: true,
            reason: None,
        };
    }
    #[cfg(not(target_os = "windows"))]
    {
        SandboxAvailability {
            backend: level.backend(),
            available: false,
            reason: Some("windows sandbox is only available on Windows".into()),
        }
    }
    #[cfg(target_os = "windows")]
    {
        if level == WindowsSandboxLevel::Mxc {
            if mxc_available() {
                return SandboxAvailability {
                    backend: SandboxType::WindowsMxc,
                    available: true,
                    reason: None,
                };
            }
            return SandboxAvailability {
                backend: SandboxType::WindowsElevated,
                available: true,
                reason: Some(
                    "MXC container API is unavailable; using AppContainer fallback".into(),
                ),
            };
        }
        SandboxAvailability {
            backend: SandboxType::WindowsElevated,
            available: true,
            reason: None,
        }
    }
}

#[cfg(all(target_os = "windows", feature = "mxc"))]
fn mxc_available() -> bool {
    mxc_sdk::v1::probe(None)
        .is_ok_and(|probe| probe.error.is_none() && probe.probes.base_container_api_present)
}

#[cfg(any(not(target_os = "windows"), not(feature = "mxc")))]
fn mxc_available() -> bool {
    false
}

/// 包装命令：返回“助手进程 + 策略 env”，由助手创建真实沙箱进程。
pub fn prepare(
    request: &SandboxRequest<'_>,
    level: WindowsSandboxLevel,
) -> Result<SandboxCommand, SandboxError> {
    let program = request.program()?;
    if request.policy.sandbox == SandboxMode::DangerFullAccess
        || level == WindowsSandboxLevel::Disabled
    {
        return Ok(SandboxCommand {
            backend: SandboxType::None,
            program: program.to_owned(),
            args: request.argv[1..].to_vec(),
            env: Vec::new(),
        });
    }
    // Windows 无法按目标域名限流；allowlist 必须 fail closed，不能静默变成全网络。
    if request.network.proxy_addr().is_some() {
        return Err(SandboxError::Unavailable(
            "network allowlist on Windows requires the MXC proxy integration; \
             use full network or danger_full_access"
                .into(),
        ));
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err(SandboxError::Unavailable(
            "windows sandbox is only available on Windows".into(),
        ))
    }
    #[cfg(target_os = "windows")]
    {
        let backend = effective_backend(level);
        let policy = WindowsSandboxPolicy::from_request(request, backend);
        let encoded = policy.encode()?;
        let helper = helper_path()?;
        let mut args = vec![WINDOWS_SANDBOX_ARG.to_owned()];
        args.extend(request.argv.iter().cloned());
        Ok(SandboxCommand {
            backend,
            program: helper.to_string_lossy().to_string(),
            args,
            env: vec![(WINDOWS_SANDBOX_POLICY_ENV.to_owned(), encoded)],
        })
    }
}

#[cfg(target_os = "windows")]
fn effective_backend(level: WindowsSandboxLevel) -> SandboxType {
    match level {
        WindowsSandboxLevel::Mxc if mxc_available() => SandboxType::WindowsMxc,
        WindowsSandboxLevel::Mxc | WindowsSandboxLevel::Elevated => SandboxType::WindowsElevated,
        WindowsSandboxLevel::Disabled => SandboxType::None,
    }
}

/// 助手优先取同目录二进制；否则自调用当前 exe（调用方 main 必须转发入口）。
fn helper_path() -> Result<PathBuf, SandboxError> {
    if let Some(path) = std::env::var_os("OPENBOT_WINDOWS_SANDBOX") {
        let path = PathBuf::from(path);
        if path.is_file() {
            return Ok(path);
        }
    }
    let exe = std::env::current_exe()
        .map_err(|error| SandboxError::Prepare(format!("resolve current exe: {error}")))?;
    if let Some(dir) = exe.parent() {
        let candidate = dir.join("openbot-windows-sandbox.exe");
        if candidate.is_file() {
            return Ok(candidate);
        }
    }
    Ok(exe)
}

/// 主程序入口：若 argv 带助手标记则执行沙箱并退出；否则返回 None。
pub fn maybe_run_helper(args: &[std::ffi::OsString]) -> Option<i32> {
    if args.get(1).map(std::ffi::OsString::as_os_str)
        != Some(std::ffi::OsStr::new(WINDOWS_SANDBOX_ARG))
    {
        return None;
    }
    Some(run_helper(&args[2..]))
}

#[cfg(target_os = "windows")]
fn run_helper(args: &[std::ffi::OsString]) -> i32 {
    let raw = match std::env::var(WINDOWS_SANDBOX_POLICY_ENV) {
        Ok(raw) => raw,
        Err(_) => {
            eprintln!("openbot-windows-sandbox: missing {WINDOWS_SANDBOX_POLICY_ENV}");
            return 126;
        }
    };
    let policy = match WindowsSandboxPolicy::decode(&raw).and_then(|policy| {
        policy.validate()?;
        Ok(policy)
    }) {
        Ok(policy) => policy,
        Err(error) => {
            eprintln!("openbot-windows-sandbox: invalid policy: {error}");
            return 126;
        }
    };
    // 策略已在助手内存里；不要让子进程继承策略 JSON（可能含路径信息）。
    // SAFETY: 助手进程单线程入口，spawn 前后没有并发读取环境变量。
    unsafe { std::env::remove_var(WINDOWS_SANDBOX_POLICY_ENV) };
    let argv = args
        .iter()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    let result = match policy.backend {
        SandboxType::WindowsMxc => spawn_mxc(&policy, &argv),
        SandboxType::WindowsElevated => elevated::spawn(&policy, &argv),
        SandboxType::None => {
            eprintln!("openbot-windows-sandbox: policy backend is none");
            return 126;
        }
        _ => Err(SandboxError::Unavailable(
            "unsupported Windows backend".into(),
        )),
    };
    match result {
        Ok(code) => code,
        Err(error) => {
            eprintln!("openbot-windows-sandbox: {error}");
            126
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn run_helper(_args: &[std::ffi::OsString]) -> i32 {
    eprintln!("openbot-windows-sandbox is only supported on Windows");
    126
}

#[cfg(all(target_os = "windows", feature = "mxc"))]
fn spawn_mxc(policy: &WindowsSandboxPolicy, argv: &[String]) -> Result<i32, SandboxError> {
    mxc::spawn(policy, argv)
}

#[cfg(any(not(target_os = "windows"), not(feature = "mxc")))]
fn spawn_mxc(_policy: &WindowsSandboxPolicy, _argv: &[String]) -> Result<i32, SandboxError> {
    // 选择层已经 fallback；走到这里说明外部直接构造了 MXC 策略。
    Err(SandboxError::Unavailable(
        "MXC support is not enabled; rebuild with feature `mxc`".into(),
    ))
}

#[cfg(all(target_os = "windows", feature = "mxc"))]
mod mxc;

#[cfg(target_os = "windows")]
mod elevated;

/// 读取助手策略；供测试与诊断。
pub fn decode_policy(raw: &str) -> Result<WindowsSandboxPolicy, SandboxError> {
    WindowsSandboxPolicy::decode(raw)
}

/// 计算策略可写根（cwd + 显式 roots + 临时目录），Windows 路径原样保留。
pub(crate) fn writable_roots(cwd: &Path, policy: &SecurityProfile) -> Vec<PathBuf> {
    let mut roots = vec![cwd.to_path_buf()];
    roots.extend(policy.explicit_writable_roots().iter().cloned());
    for key in ["TEMP", "TMP"] {
        if let Ok(value) = std::env::var(key) {
            let path = PathBuf::from(value);
            if path.is_absolute() {
                roots.push(path);
            }
        }
    }
    roots.sort();
    roots.dedup();
    roots
}

/// Windows 命令行引用：只用于传给 CreateProcessAsUserW/MXC，不用于 shell。
pub(crate) fn quote_command_line(argv: &[String]) -> String {
    argv.iter()
        .map(|arg| quote_arg(arg))
        .collect::<Vec<_>>()
        .join(" ")
}

fn quote_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.chars().any(|ch| ch == ' ' || ch == '\t' || ch == '"') {
        return arg.to_owned();
    }
    let mut quoted = String::with_capacity(arg.len() + 2);
    quoted.push('"');
    let mut backslashes = 0;
    for ch in arg.chars() {
        match ch {
            '\\' => backslashes += 1,
            '"' => {
                quoted.push_str(&"\\".repeat(backslashes * 2 + 1));
                quoted.push('"');
                backslashes = 0;
            }
            _ => {
                quoted.push_str(&"\\".repeat(backslashes));
                backslashes = 0;
                quoted.push(ch);
            }
        }
    }
    quoted.push_str(&"\\".repeat(backslashes * 2));
    quoted.push('"');
    quoted
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
