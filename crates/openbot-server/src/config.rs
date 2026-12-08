//! 服务器配置：bootstrap 环境变量 + `config.json`。
//! 负责校验 bind/路径/agent 参数；模型由 models.json 注册表解析。
//! 配置错误必须 fail fast，不能带着半套配置启动。

use std::net::SocketAddr;
use std::path::PathBuf;

use openbot_core::{ApprovalPolicy, McpServerRef, SandboxMode};
use openbot_gateway::config_store::{AppConfig, ConfigStore};

/// 启动配置。
#[derive(Clone, Debug)]
pub struct ServerConfig {
    pub bind: SocketAddr,
    pub data_dir: PathBuf,
    pub workspace: PathBuf,
    /// config.json 路径；PUT /api/config 写入同一文件。
    pub config_path: PathBuf,
    /// models.json 路径；组合根据此创建 ModelRegistry。
    pub models_path: PathBuf,
    pub agent_id: String,
    pub agent_version: u32,
    pub system_prompt: String,
    pub allowed_tools: Vec<String>,
    /// AgentSpec 的 MCP server 配置；密钥只存变量名。
    pub mcp_servers: Vec<McpServerRef>,
    /// 单个 MCP 请求/握手超时。
    pub mcp_timeout_ms: u64,
    /// skill root 目录；逗号分隔，按顺序表示优先级。
    pub skill_roots: Vec<PathBuf>,
    /// 是否注册 code mode `exec` 工具。
    pub code_mode: bool,
    /// 脚本可经 `tools.call` 调用的工具名；必须已注册。
    pub code_mode_tools: Vec<String>,
    pub approval: ApprovalPolicy,
    /// codex SandboxMode：read_only / workspace_write / danger_full_access。
    pub sandbox: SandboxMode,
    /// 对应 codex NetworkSandboxPolicy：false = restricted。
    pub network: bool,
    /// 允许的域名；空 = 全网络，非空 = 仅代理放行。
    pub network_allow: Vec<String>,
    /// workspace 之外的额外可写目录。
    pub writable_roots: Vec<PathBuf>,
    /// 追加的只读拒绝 glob。
    pub unreadable_globs: Vec<String>,
    pub max_processes: u64,
    pub max_memory_mb: u64,
    pub cpu_seconds: u64,
    pub max_steps: u32,
    pub max_tool_calls: u32,
    pub max_spawn_depth: u32,
    pub max_output_tokens: u32,
    pub turn_timeout_ms: u64,
    pub approval_timeout_ms: u64,
    pub drain_timeout_ms: u64,
    /// mock provider 的行为；models.json 选择 provider `mock` 时使用。
    pub mock_mode: String,
    /// 可选 admin token；设置后 /admin/* 需要 Bearer。
    pub admin_token: Option<String>,
    /// 可选 A2A Bearer token；设置后 /a2a 需要 Authorization。
    pub a2a_token: Option<String>,
    /// A2A 固定窗口请求上限；0 表示不限流。
    pub a2a_rate_limit: u32,
    pub a2a_rate_window_ms: u64,
    /// kameo remote 的节点 id；注册名 `node/{node_id}`。
    pub node_id: String,
    /// 可选 kameo remote listen multiaddr；未设置则不起 remote swarm。
    pub remote_listen: Option<String>,
    pub remote_lease_ms: u64,
}

/// 配置错误；不包含密钥。
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    #[error("{0} is invalid: {1}")]
    Invalid(&'static str, String),
    #[error("workspace {0} is not a directory")]
    Workspace(String),
}

impl ServerConfig {
    /// 从环境变量读取；`dotenvy` 由 main 先加载。
    pub fn from_env() -> Result<Self, ConfigError> {
        let bind_raw = env_or("OPENBOT_BIND", "127.0.0.1:8787");
        let bind = bind_raw
            .parse::<SocketAddr>()
            .map_err(|_| ConfigError::Invalid("OPENBOT_BIND", bind_raw))?;
        let workspace = PathBuf::from(env_or("OPENBOT_WORKSPACE", "."));
        let workspace = std::fs::canonicalize(&workspace)
            .map_err(|_| ConfigError::Workspace(workspace.display().to_string()))?;
        if !workspace.is_dir() {
            return Err(ConfigError::Workspace(workspace.display().to_string()));
        }
        let data_dir = PathBuf::from(env_or("OPENBOT_DATA_DIR", "./data"));
        let protocol_raw = env_or("OPENBOT_MODEL_PROTOCOL", "chat_completions");
        let protocol = parse_protocol(&protocol_raw)
            .ok_or(ConfigError::Invalid("OPENBOT_MODEL_PROTOCOL", protocol_raw))?;
        let default_base = match protocol {
            ModelProtocol::Messages => "https://api.deepseek.com/anthropic",
            ModelProtocol::ChatCompletions | ModelProtocol::Responses => "https://api.deepseek.com",
        };
        let approval_raw = env_or("OPENBOT_APPROVAL", "on_risk");
        let approval = parse_approval(&approval_raw)
            .ok_or(ConfigError::Invalid("OPENBOT_APPROVAL", approval_raw))?;
        let sandbox_raw = env_or("OPENBOT_SANDBOX", "workspace_write");
        let sandbox = parse_sandbox(&sandbox_raw)
            .ok_or(ConfigError::Invalid("OPENBOT_SANDBOX", sandbox_raw))?;
        let network = parse_bool("OPENBOT_NETWORK", false)?;
        let network_allow = parse_name_list(&env_or("OPENBOT_NETWORK_ALLOW", ""));
        let writable_roots = parse_path_list(&env_or("OPENBOT_WRITABLE_ROOTS", ""));
        let unreadable_globs = parse_name_list(&env_or("OPENBOT_UNREADABLE_GLOBS", ""));
        let max_processes = env_u64("OPENBOT_MAX_PROCESSES", 0)?;
        let max_memory_mb = env_u64("OPENBOT_MAX_MEMORY_MB", 0)?;
        let cpu_seconds = env_u64("OPENBOT_CPU_SECONDS", 0)?;
        let allowed_tools = env_or(
            "OPENBOT_TOOLS",
            "exec_command,write_stdin,apply_patch,update_plan,view_image,spawn_agent,send_input,wait_agent,close_agent,request_user_input,request_permissions",
        )
            .split(',')
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let mcp_timeout_ms = env_u64("OPENBOT_MCP_TIMEOUT_MS", 10_000)?;
        if mcp_timeout_ms == 0 {
            return Err(ConfigError::Invalid(
                "OPENBOT_MCP_TIMEOUT_MS",
                "must be greater than zero".to_owned(),
            ));
        }
        let a2a_rate_limit = env_u32("OPENBOT_A2A_RATE_LIMIT", 120)?;
        let a2a_rate_window_ms = env_u64("OPENBOT_A2A_RATE_WINDOW_MS", 60_000)?;
        if a2a_rate_limit > 0 && a2a_rate_window_ms == 0 {
            return Err(ConfigError::Invalid(
                "OPENBOT_A2A_RATE_WINDOW_MS",
                "must be greater than zero when rate limiting is enabled".to_owned(),
            ));
        }

        Ok(Self {
            bind,
            data_dir,
            workspace,
            agent_id: env_or("OPENBOT_AGENT_ID", "coder"),
            agent_version: env_u32("OPENBOT_AGENT_VERSION", 1)?,
            model_provider: env_or("OPENBOT_MODEL_PROVIDER", "deepseek"),
            model: env_or("OPENBOT_MODEL", "deepseek-chat"),
            protocol,
            base_url: env_or("OPENBOT_API_BASE", default_base),
            api_key_env: env_or("OPENBOT_API_KEY_ENV", "DEEPSEEK_API_KEY"),
            system_prompt: env_or("OPENBOT_SYSTEM_PROMPT", crate::prompt::CODEX_DEFAULT_PROMPT),
            allowed_tools,
            mcp_servers: parse_mcp_servers_env()?,
            mcp_timeout_ms,
            skill_roots: parse_skill_roots(&env_or("OPENBOT_SKILLS_DIR", "")),
            code_mode: parse_bool("OPENBOT_CODE_MODE", false)?,
            code_mode_tools: parse_name_list(&env_or("OPENBOT_CODE_MODE_TOOLS", "")),
            approval,
            sandbox,
            network,
            network_allow,
            writable_roots,
            unreadable_globs,
            max_processes,
            max_memory_mb,
            cpu_seconds,
            max_steps: env_u32("OPENBOT_MAX_STEPS", 50)?,
            max_tool_calls: env_u32("OPENBOT_MAX_TOOL_CALLS", 100)?,
            max_spawn_depth: env_u32("OPENBOT_MAX_SPAWN_DEPTH", 1)?,
            max_output_tokens: env_u32("OPENBOT_MAX_TOKENS", 8_192)?,
            turn_timeout_ms: env_u64("OPENBOT_TURN_TIMEOUT_MS", 30 * 60 * 1000)?,
            approval_timeout_ms: env_u64("OPENBOT_APPROVAL_TIMEOUT_MS", 5 * 60 * 1000)?,
            drain_timeout_ms: env_u64("OPENBOT_DRAIN_TIMEOUT_MS", 5_000)?,
            mock_mode: env_or("OPENBOT_MOCK_MODE", "echo"),
            admin_token: std::env::var("OPENBOT_ADMIN_TOKEN")
                .ok()
                .filter(|token| !token.trim().is_empty()),
            a2a_token: std::env::var("OPENBOT_A2A_TOKEN")
                .ok()
                .filter(|token| !token.trim().is_empty()),
            a2a_rate_limit,
            a2a_rate_window_ms,
            node_id: env_or("OPENBOT_NODE_ID", "local"),
            remote_listen: std::env::var("OPENBOT_REMOTE_LISTEN")
                .ok()
                .filter(|addr| !addr.trim().is_empty()),
            remote_lease_ms: env_u64("OPENBOT_REMOTE_LEASE_MS", 15_000)?,
        })
    }
}

fn env_or(name: &str, default: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| default.to_owned())
}

/// `OPENBOT_MCP_SERVERS`：JSON 数组；空值表示禁用 MCP。
fn parse_mcp_servers_env() -> Result<Vec<McpServerRef>, ConfigError> {
    let Ok(raw) = std::env::var("OPENBOT_MCP_SERVERS") else {
        return Ok(Vec::new());
    };
    parse_mcp_servers(&raw).map_err(|error| ConfigError::Invalid("OPENBOT_MCP_SERVERS", error))
}

fn parse_mcp_servers(raw: &str) -> Result<Vec<McpServerRef>, String> {
    if raw.trim().is_empty() {
        return Ok(Vec::new());
    }
    serde_json::from_str::<Vec<McpServerRef>>(raw).map_err(|error| error.to_string())
}

/// 逗号分隔；空项忽略，顺序即 root 优先级。
fn parse_skill_roots(raw: &str) -> Vec<PathBuf> {
    raw.split(',')
        .map(str::trim)
        .filter(|root| !root.is_empty())
        .map(PathBuf::from)
        .collect()
}

fn parse_name_list(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect()
}

fn parse_bool(name: &'static str, default: bool) -> Result<bool, ConfigError> {
    match std::env::var(name) {
        Err(_) => Ok(default),
        Ok(raw) => match raw.trim().to_ascii_lowercase().as_str() {
            "" => Ok(default),
            "1" | "true" | "yes" | "on" => Ok(true),
            "0" | "false" | "no" | "off" => Ok(false),
            _ => Err(ConfigError::Invalid(name, raw)),
        },
    }
}

fn env_u32(name: &'static str, default: u32) -> Result<u32, ConfigError> {
    match std::env::var(name) {
        Err(_) => Ok(default),
        Ok(raw) => raw
            .parse::<u32>()
            .map_err(|_| ConfigError::Invalid(name, raw)),
    }
}

fn env_u64(name: &'static str, default: u64) -> Result<u64, ConfigError> {
    match std::env::var(name) {
        Err(_) => Ok(default),
        Ok(raw) => raw
            .parse::<u64>()
            .map_err(|_| ConfigError::Invalid(name, raw)),
    }
}

fn parse_protocol(raw: &str) -> Option<ModelProtocol> {
    match raw.to_ascii_lowercase().as_str() {
        "chat_completions" | "chat" | "openai-chat" => Some(ModelProtocol::ChatCompletions),
        "responses" | "openai-responses" => Some(ModelProtocol::Responses),
        "messages" | "anthropic" => Some(ModelProtocol::Messages),
        _ => None,
    }
}

fn parse_approval(raw: &str) -> Option<ApprovalPolicy> {
    match raw.to_ascii_lowercase().as_str() {
        "never" => Some(ApprovalPolicy::Never),
        "on_risk" | "on-risk" | "on_request" | "on-request" | "untrusted" | "on_failure"
        | "on-failure" => Some(ApprovalPolicy::OnRisk),
        "always" => Some(ApprovalPolicy::Always),
        _ => None,
    }
}

/// codex 的 SandboxMode 拼写同时接受连字符与下划线。
fn parse_sandbox(raw: &str) -> Option<SandboxMode> {
    match raw.to_ascii_lowercase().as_str() {
        "read_only" | "read-only" => Some(SandboxMode::ReadOnly),
        "workspace_write" | "workspace-write" => Some(SandboxMode::WorkspaceWrite),
        "danger_full_access" | "danger-full-access" => Some(SandboxMode::DangerFullAccess),
        _ => None,
    }
}

fn parse_path_list(raw: &str) -> Vec<PathBuf> {
    raw.split(',')
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .collect()
}

#[cfg(test)]
#[path = "config_test.rs"]
mod tests;
