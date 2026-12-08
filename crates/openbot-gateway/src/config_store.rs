//! 应用配置持久化：`config.json` 是 agent/limits/security/mcp/skills/codeMode 的唯一来源。
//! 负责首次启动写骨架、读取与校验后原子保存；不负责模型/密钥（在 models.json）。
//! bind/dataDir/workspace 允许 env 覆盖，但文件仍是可读的默认值。

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

use openbot_core::McpServerRef;
use serde::{Deserialize, Serialize};

/// config.json 内的 MCP server；camelCase 与设置页一致，构建 AgentSpec 时转 core 类型。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServerConfig {
    pub name: String,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub env_from_parent: Vec<String>,
    #[serde(default)]
    pub cwd: Option<PathBuf>,
}

impl From<McpServerConfig> for McpServerRef {
    fn from(config: McpServerConfig) -> Self {
        Self {
            name: config.name,
            command: config.command,
            args: config.args,
            env: config.env,
            env_from_parent: config.env_from_parent,
            cwd: config.cwd,
        }
    }
}

/// agent 定义；model 不在这里，模型由 models.json 的默认值决定。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentConfig {
    pub id: String,
    pub version: u32,
    pub system_prompt: String,
    pub tools: Vec<String>,
    /// `never` / `on_risk` / `always`。
    pub approval: String,
}

/// turn 与输出预算。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LimitsConfig {
    pub max_steps: u32,
    pub max_tool_calls: u32,
    pub turn_timeout_ms: u64,
    pub max_output_tokens: u32,
    pub max_spawn_depth: u32,
}

/// 沙箱与资源限制；语义与 `openbot_core::SecurityProfile` 一致。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SecurityConfig {
    /// `read_only` / `workspace_write` / `danger_full_access`。
    pub sandbox: String,
    pub network: bool,
    #[serde(default)]
    pub network_allow: Vec<String>,
    #[serde(default)]
    pub writable_roots: Vec<PathBuf>,
    #[serde(default)]
    pub unreadable_globs: Vec<String>,
    #[serde(default)]
    pub max_processes: u64,
    #[serde(default)]
    pub max_memory_mb: u64,
    #[serde(default)]
    pub cpu_seconds: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillsConfig {
    #[serde(default)]
    pub roots: Vec<PathBuf>,
    #[serde(default)]
    pub allow: Vec<String>,
    #[serde(default)]
    pub max_index_chars: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodeModeConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub tools: Vec<String>,
}

/// A2A 限流；token 仍在 env，避免密钥进配置文件。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct A2aConfig {
    pub rate_limit: u32,
    pub rate_window_ms: u64,
}

/// `config.json` 文档。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConfig {
    pub bind: String,
    pub data_dir: PathBuf,
    pub workspace: PathBuf,
    pub agent: AgentConfig,
    pub limits: LimitsConfig,
    pub security: SecurityConfig,
    #[serde(default)]
    pub mcp: Vec<McpServerConfig>,
    pub skills: SkillsConfig,
    pub code_mode: CodeModeConfig,
    pub a2a: A2aConfig,
}

impl AppConfig {
    /// 首次启动写入的骨架；调用方（组合根）会补上默认 system prompt。
    #[must_use]
    pub fn skeleton(data_dir: PathBuf, workspace: PathBuf) -> Self {
        Self {
            bind: "127.0.0.1:8787".to_owned(),
            data_dir,
            workspace,
            agent: AgentConfig {
                id: "coder".to_owned(),
                version: 1,
                system_prompt: String::new(),
                tools: default_tools(),
                approval: "on_risk".to_owned(),
            },
            limits: LimitsConfig {
                max_steps: 50,
                max_tool_calls: 100,
                turn_timeout_ms: 30 * 60 * 1000,
                max_output_tokens: 8_192,
                max_spawn_depth: 1,
            },
            security: SecurityConfig {
                sandbox: "workspace_write".to_owned(),
                network: false,
                network_allow: Vec::new(),
                writable_roots: Vec::new(),
                unreadable_globs: Vec::new(),
                max_processes: 0,
                max_memory_mb: 0,
                cpu_seconds: 0,
            },
            mcp: Vec::new(),
            skills: SkillsConfig {
                roots: Vec::new(),
                allow: Vec::new(),
                max_index_chars: 0,
            },
            code_mode: CodeModeConfig {
                enabled: false,
                tools: Vec::new(),
            },
            a2a: A2aConfig {
                rate_limit: 120,
                rate_window_ms: 60_000,
            },
        }
    }
}

fn default_tools() -> Vec<String> {
    [
        "exec_command",
        "write_stdin",
        "apply_patch",
        "update_plan",
        "view_image",
        "spawn_agent",
        "send_input",
        "wait_agent",
        "close_agent",
        "request_user_input",
        "request_permissions",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect()
}

/// 文件型配置存储；读取返回克隆，写入先校验再原子替换。
pub struct ConfigStore {
    path: PathBuf,
    inner: RwLock<AppConfig>,
}

impl ConfigStore {
    /// 读取 `path`；不存在时写入 `defaults`。
    pub fn load_or_create(path: impl Into<PathBuf>, defaults: AppConfig) -> io::Result<Self> {
        let path = path.into();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let config = match fs::read_to_string(&path) {
            Ok(raw) => serde_json::from_str::<AppConfig>(&raw)
                .map_err(|error| io::Error::other(format!("config.json: {error}")))?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                write_file(&path, &defaults).map_err(io::Error::other)?;
                defaults
            }
            Err(error) => return Err(error),
        };
        validate(&config).map_err(io::Error::other)?;
        Ok(Self {
            path,
            inner: RwLock::new(config),
        })
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn get(&self) -> AppConfig {
        self.inner
            .read()
            .map(|config| config.clone())
            .unwrap_or_else(|poisoned| poisoned.into_inner().clone())
    }

    pub fn put(&self, config: AppConfig) -> Result<AppConfig, String> {
        validate(&config)?;
        let mut guard = self
            .inner
            .write()
            .map_err(|_| "配置存储不可用".to_owned())?;
        write_file(&self.path, &config)?;
        *guard = config.clone();
        Ok(config)
    }
}

fn validate(config: &AppConfig) -> Result<(), String> {
    let bind = config.bind.trim();
    bind.parse::<SocketAddr>()
        .map_err(|_| format!("bind `{bind}` is not a socket address"))?;
    if config.workspace.as_os_str().is_empty() {
        return Err("workspace must be non-empty".to_owned());
    }
    if config.agent.id.trim().is_empty() {
        return Err("agent.id must be non-empty".to_owned());
    }
    if config.agent.version == 0 {
        return Err("agent.version must be >= 1".to_owned());
    }
    if config.agent.tools.iter().any(|tool| tool.trim().is_empty()) {
        return Err("agent.tools cannot contain empty names".to_owned());
    }
    if !matches!(
        config.agent.approval.as_str(),
        "never" | "on_risk" | "always"
    ) {
        return Err(format!(
            "agent.approval `{}` must be never/on_risk/always",
            config.agent.approval
        ));
    }
    if config.limits.max_steps == 0
        || config.limits.max_tool_calls == 0
        || config.limits.turn_timeout_ms == 0
    {
        return Err("limits maxSteps/maxToolCalls/turnTimeoutMs must be > 0".to_owned());
    }
    if !matches!(
        config.security.sandbox.as_str(),
        "read_only" | "workspace_write" | "danger_full_access"
    ) {
        return Err(format!(
            "security.sandbox `{}` must be read_only/workspace_write/danger_full_access",
            config.security.sandbox
        ));
    }
    let mut names = std::collections::HashSet::new();
    for server in &config.mcp {
        if server.name.trim().is_empty() || server.command.trim().is_empty() {
            return Err("mcp name and command must be non-empty".to_owned());
        }
        if !server
            .name
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '-'))
        {
            return Err(format!(
                "mcp server name `{}` must match [A-Za-z0-9_-]",
                server.name
            ));
        }
        if !names.insert(server.name.clone()) {
            return Err(format!("duplicate mcp server name `{}`", server.name));
        }
    }
    if config.a2a.rate_limit > 0 && config.a2a.rate_window_ms == 0 {
        return Err("a2a.rateWindowMs must be > 0 when rate limiting is enabled".to_owned());
    }
    Ok(())
}

fn write_file(path: &Path, config: &AppConfig) -> Result<(), String> {
    let json = serde_json::to_string_pretty(config).map_err(|error| error.to_string())?;
    let temp = path.with_extension("json.tmp");
    fs::write(&temp, json).map_err(|error| error.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Err(error) = fs::set_permissions(&temp, fs::Permissions::from_mode(0o600)) {
            tracing::warn!(%error, "failed to restrict config.json permissions");
        }
    }
    fs::rename(&temp, path).map_err(|error| error.to_string())
}

#[cfg(test)]
#[path = "config_store_test.rs"]
mod tests;
