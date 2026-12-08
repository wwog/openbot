//! Windows 助手策略：在父进程编码、在沙箱助手进程解码。
//! 只含路径与开关；不包含密钥、完整环境或事件。
//! deny 路径在这里展开为具体文件，避免助手在受限制环境里再做 glob。

use std::path::PathBuf;

use openbot_core::{SandboxNetwork, SandboxRequest, SandboxType};

/// 敏感目录：即使可写 workspace 也拒绝读取。
const SENSITIVE_DIRS: &[&str] = &[".ssh", ".aws", ".gnupg", ".netrc"];

/// 跨进程序列化的沙箱策略。
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WindowsSandboxPolicy {
    pub backend: SandboxType,
    pub cwd: PathBuf,
    pub writable_roots: Vec<PathBuf>,
    pub readable_roots: Vec<PathBuf>,
    pub deny_paths: Vec<PathBuf>,
    pub network: bool,
    /// 0 表示不限制；AppContainer 后端无法精确执行时忽略。
    pub max_processes: u64,
    pub max_memory_mb: u64,
    pub cpu_seconds: u64,
}

impl WindowsSandboxPolicy {
    pub(crate) fn from_request(request: &SandboxRequest<'_>, backend: SandboxType) -> Self {
        let profile = request.policy;
        let writable_roots = super::writable_roots(request.cwd, profile);
        let mut readable_roots = vec![request.cwd.to_path_buf()];
        readable_roots.extend(profile.readable_roots.iter().cloned());
        // 工具链通常装在用户 PATH（如 ~/.cargo/bin）；AppContainer 需要显式读授权。
        if let Some(path) = std::env::var_os("PATH") {
            readable_roots.extend(
                std::env::split_paths(&path).filter(|path| path.is_absolute() && path.exists()),
            );
        }
        readable_roots.sort();
        readable_roots.dedup();
        let mut deny_paths = expand_denies(&profile.unreadable_globs);
        if let Ok(home) = std::env::var("USERPROFILE") {
            for relative in SENSITIVE_DIRS {
                let path = PathBuf::from(&home).join(relative);
                if path.exists() {
                    deny_paths.push(path);
                }
            }
        }
        deny_paths.sort();
        deny_paths.dedup();
        Self {
            backend,
            cwd: request.cwd.to_path_buf(),
            writable_roots,
            readable_roots,
            deny_paths,
            network: !matches!(request.network, SandboxNetwork::Disabled),
            max_processes: profile.max_processes,
            max_memory_mb: profile.max_memory_mb,
            cpu_seconds: profile.cpu_seconds,
        }
    }

    /// 编码成 JSON；错误信息不回显路径内容之外的东西。
    pub fn encode(&self) -> Result<String, openbot_core::SandboxError> {
        serde_json::to_string(self)
            .map_err(|error| openbot_core::SandboxError::Prepare(format!("encode policy: {error}")))
    }

    pub fn decode(raw: &str) -> Result<Self, openbot_core::SandboxError> {
        serde_json::from_str(raw)
            .map_err(|error| openbot_core::SandboxError::Prepare(format!("decode policy: {error}")))
    }

    /// 校验助手不会拿到空命令或危险策略组合。
    pub fn validate(&self) -> Result<(), openbot_core::SandboxError> {
        if self.cwd.as_os_str().is_empty() {
            return Err(openbot_core::SandboxError::InvalidRequest(
                "cwd must be non-empty".into(),
            ));
        }
        if !self.cwd.is_absolute() {
            return Err(openbot_core::SandboxError::InvalidRequest(
                "cwd must be absolute".into(),
            ));
        }
        if self.backend == SandboxType::None {
            return Err(openbot_core::SandboxError::InvalidRequest(
                "helper must not receive a none backend".into(),
            ));
        }
        Ok(())
    }
}

fn expand_denies(globs: &[String]) -> Vec<PathBuf> {
    const MAX_MATCHES: usize = 1024;
    let mut paths = Vec::new();
    for pattern in globs {
        let pattern = if let Some(rest) = pattern.strip_prefix("~/") {
            match std::env::var("USERPROFILE") {
                Ok(home) => format!("{home}\\{rest}"),
                Err(_) => continue,
            }
        } else {
            pattern.clone()
        };
        let Ok(matches) = glob::glob(&pattern) else {
            continue;
        };
        for path in matches.flatten().take(MAX_MATCHES) {
            if path.exists() {
                paths.push(path);
            }
        }
    }
    paths
}

#[cfg(test)]
#[path = "policy_test.rs"]
mod tests;
