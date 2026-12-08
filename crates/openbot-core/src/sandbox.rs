//! 平台无关的沙箱契约：后端类型、启动请求、包装结果、拒绝信号。
//! 只描述“要启动什么、由哪个后端隔离”，不做路径解析、不访问文件系统、不 spawn。
//! 平台 crate（openbot-sandbox-{mac,linux,win}）负责把请求变成真实 argv/进程。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::spec::SecurityProfile;

/// 实际执行隔离的后端；`None` 表示显式 danger_full_access。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SandboxType {
    None,
    MacosSeatbelt,
    LinuxBwrap,
    /// Windows MXC 进程容器；需要启用 `windows-mxc` feature 且系统支持。
    WindowsMxc,
    /// Windows elevated/AppContainer 后备；不依赖 MXC SDK。
    WindowsElevated,
}

impl SandboxType {
    /// 是否是真实隔离后端（不是 None）。
    #[must_use]
    pub fn is_sandboxed(self) -> bool {
        !matches!(self, Self::None)
    }

    /// 用户可见名称；错误文案和事件里使用。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::MacosSeatbelt => "macos_seatbelt",
            Self::LinuxBwrap => "linux_bwrap",
            Self::WindowsMxc => "windows_mxc",
            Self::WindowsElevated => "windows_elevated",
        }
    }
}

/// 网络策略；与 `SecurityProfile.network*` 对应。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SandboxNetwork {
    /// 完全断网。
    Disabled,
    /// 全网络。
    Full,
    /// 只允许本机代理端口；DNS/直连被后端拒绝。
    Proxy(std::net::SocketAddr),
}

impl SandboxNetwork {
    #[must_use]
    pub fn is_disabled(self) -> bool {
        matches!(self, Self::Disabled)
    }

    #[must_use]
    pub fn is_full(self) -> bool {
        matches!(self, Self::Full)
    }

    #[must_use]
    pub fn proxy_addr(self) -> Option<std::net::SocketAddr> {
        match self {
            Self::Proxy(addr) => Some(addr),
            Self::Disabled | Self::Full => None,
        }
    }
}

/// 平台 sandbox 的启动请求。
#[derive(Clone, Copy, Debug)]
pub struct SandboxRequest<'a> {
    /// 原始 argv；argv[0] 是程序，其余是参数。
    pub argv: &'a [String],
    /// 命令工作目录；必须已解析为绝对路径。
    pub cwd: &'a Path,
    /// session 级授权快照；后端只消费，不修改。
    pub policy: &'a SecurityProfile,
    pub network: SandboxNetwork,
    /// 是否分配 PTY；seatbelt 需要额外允许 ioctl。
    pub tty: bool,
}

impl SandboxRequest<'_> {
    /// 校验 argv 非空并返回程序名。
    pub fn program(&self) -> Result<&str, SandboxError> {
        self.argv
            .first()
            .map(String::as_str)
            .filter(|program| !program.is_empty())
            .ok_or_else(|| SandboxError::InvalidRequest("command must be non-empty".into()))
    }
}

/// 平台后端返回的已包装命令；调用方负责加 env/stdio 并 spawn。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SandboxCommand {
    pub backend: SandboxType,
    pub program: String,
    pub args: Vec<String>,
    /// 后端要求的额外环境变量（例如 Windows 助手通道）；调用方合并进 Command。
    pub env: Vec<(String, String)>,
}

impl SandboxCommand {
    /// 未包装时的原样命令；danger_full_access 和 Disabled 后端使用。
    #[must_use]
    pub fn passthrough(argv: &[String]) -> Self {
        let mut iter = argv.iter().cloned();
        let program = iter.next().unwrap_or_default();
        Self {
            backend: SandboxType::None,
            program,
            args: iter.collect(),
            env: Vec::new(),
        }
    }
}

/// 平台是否具备该后端；`prepare` 之前的快速探测。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SandboxAvailability {
    pub backend: SandboxType,
    pub available: bool,
    /// 不可用原因；可直接展示给用户，不包含密钥。
    pub reason: Option<String>,
}

/// 沙箱准备错误；区分“策略拒绝”和“后端不可用”。
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SandboxError {
    #[error("invalid sandbox request: {0}")]
    InvalidRequest(String),
    #[error("sandbox backend unavailable: {0}")]
    Unavailable(String),
    #[error("sandbox path rejected: {0}")]
    PathRejected(String),
    #[error("sandbox preparation failed: {0}")]
    Prepare(String),
}

/// 后端被拒绝的粗分类；UI 用稳定文案，不解析平台原始字符串。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SandboxDenial {
    FileRead,
    FileWrite,
    Network,
    Process,
    Unknown,
}

/// 判断命令输出是否像沙箱拒绝；只用于提示，不作为安全边界。
#[must_use]
pub fn detect_denial(
    backend: SandboxType,
    stderr: &str,
    exit_code: Option<i32>,
) -> Option<SandboxDenial> {
    if backend == SandboxType::None {
        return None;
    }
    let lower = stderr.to_ascii_lowercase();
    match backend {
        SandboxType::MacosSeatbelt => {
            // sandbox-exec 退出码 65 常用于策略拒绝；stderr 文本是主要信号。
            // 新建文件被拒时 shell 报 EACCES（"Permission denied"），写已有文件
            // 才通常是 EPERM（"Operation not permitted"），两者都必须识别。
            if lower.contains("operation not permitted")
                || lower.contains("permission denied")
                || lower.contains("deny file")
                || lower.contains("sandbox violation")
            {
                Some(if lower.contains("network") || lower.contains("socket") {
                    SandboxDenial::Network
                } else if lower.contains("read") {
                    SandboxDenial::FileRead
                } else if lower.contains("write")
                    || lower.contains("unlink")
                    || lower.contains("permission denied")
                {
                    SandboxDenial::FileWrite
                } else {
                    SandboxDenial::Unknown
                })
            } else if exit_code == Some(65) {
                Some(SandboxDenial::Unknown)
            } else {
                None
            }
        }
        SandboxType::LinuxBwrap => {
            if lower.contains("permission denied")
                || lower.contains("operation not permitted")
                || lower.contains("read-only file system")
                || lower.contains("bwrap:")
            {
                Some(if lower.contains("network") || lower.contains("connect") {
                    SandboxDenial::Network
                } else if lower.contains("read-only") {
                    SandboxDenial::FileWrite
                } else {
                    SandboxDenial::Unknown
                })
            } else {
                None
            }
        }
        SandboxType::WindowsMxc | SandboxType::WindowsElevated => {
            if lower.contains("access is denied")
                || lower.contains("access denied")
                || lower.contains("0x5")
                || lower.contains("privilege")
            {
                Some(SandboxDenial::FileWrite)
            } else {
                None
            }
        }
        SandboxType::None => None,
    }
}

/// 把相对路径解析到 cwd 内；拒绝绝对路径和 `..`。
pub fn resolve_workdir(cwd: &Path, workdir: Option<&str>) -> Result<PathBuf, SandboxError> {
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
        return Err(SandboxError::PathRejected(
            "workdir must be a relative path inside the workspace".into(),
        ));
    }
    Ok(cwd.join(path))
}

#[cfg(test)]
#[path = "sandbox_test.rs"]
mod tests;
