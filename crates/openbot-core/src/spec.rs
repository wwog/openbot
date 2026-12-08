//! Agent 与 Session 的不可变定义。
//! AgentSpec 只描述“是什么”：模型、提示词、工具策略、限制、安全画像。
//! 不负责运行、provider 解析、会话状态；content_hash 用于事件与可复现。

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::approval::ApprovalPolicy;
use crate::ids::{AgentId, AgentRef, BotId, ProjectId, SessionId};

/// 模型引用；provider 由组合根按 id 解析。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelRef {
    pub provider: String,
    pub model: String,
}

impl ModelRef {
    #[must_use]
    pub fn new(provider: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            provider: provider.into(),
            model: model.into(),
        }
    }
}

/// 提示词资产：base instructions 按顺序拼接，项目指令单独一层。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptPlan {
    pub system: Vec<String>,
    pub project_instructions: Option<String>,
}

impl PromptPlan {
    /// 实际发给模型的 system 文本；保持顺序，便于 prompt cache。
    #[must_use]
    pub fn rendered(&self) -> Vec<String> {
        self.system.clone()
    }
}

/// 工具可见性与审批策略。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolPolicy {
    /// 白名单；空表示模型看不到任何工具（最小权限）。
    pub allow: Vec<String>,
    /// 黑名单；优先于 allow。
    pub deny: Vec<String>,
    pub approval: ApprovalPolicy,
}

impl ToolPolicy {
    #[must_use]
    pub fn allows(&self, tool: &str) -> bool {
        if self.deny.iter().any(|name| name == tool) {
            return false;
        }
        self.allow.iter().any(|name| name == tool)
    }

    #[must_use]
    pub fn with_approval(mut self, approval: ApprovalPolicy) -> Self {
        self.approval = approval;
        self
    }
}

/// Agent 级预算；turn 级预算在创建 Turn 时复制并允许收紧。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentLimits {
    pub max_steps: u32,
    pub max_tool_calls: u32,
    pub turn_timeout_ms: u64,
    pub max_output_tokens: u32,
    /// 子代理最大嵌套深度；根会话 depth=0，默认只允许一层子代理（对齐 codex）。
    #[serde(default = "default_max_spawn_depth")]
    pub max_spawn_depth: u32,
}

fn default_max_spawn_depth() -> u32 {
    1
}

impl Default for AgentLimits {
    fn default() -> Self {
        Self {
            max_steps: 50,
            max_tool_calls: 100,
            turn_timeout_ms: 30 * 60 * 1000,
            max_output_tokens: 8192,
            max_spawn_depth: default_max_spawn_depth(),
        }
    }
}

/// 沙箱语义对齐 codex；具体执行由 runtime 实现。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SandboxMode {
    ReadOnly,
    #[default]
    WorkspaceWrite,
    DangerFullAccess,
}

/// 安全画像；字段语义对齐 codex 的 SandboxPolicy。
/// `writable_roots` 是 workspace 之外的额外可写目录；空表示只写 cwd。
/// `network` 对应 codex 的 NetworkSandboxPolicy：false = restricted，true = enabled。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecurityProfile {
    pub sandbox: SandboxMode,
    /// false = 无网络；true + 空 allowlist = 全网络；true + allowlist = 仅代理允许的域名。
    pub network: bool,
    #[serde(default)]
    pub network_allow: Vec<String>,
    #[serde(default)]
    pub writable_roots: Vec<PathBuf>,
    /// 只读工具也允许访问的额外目录（例如只读挂载）。
    #[serde(default)]
    pub readable_roots: Vec<PathBuf>,
    /// 默认只读、按 glob 拒绝的路径；用于收敛“全盘读”。
    #[serde(default)]
    pub unreadable_globs: Vec<String>,
    /// 0 表示不限制。
    #[serde(default)]
    pub max_processes: u64,
    #[serde(default)]
    pub max_memory_mb: u64,
    #[serde(default)]
    pub cpu_seconds: u64,
}

impl Default for SecurityProfile {
    fn default() -> Self {
        Self {
            sandbox: SandboxMode::WorkspaceWrite,
            network: false,
            network_allow: Vec::new(),
            writable_roots: Vec::new(),
            readable_roots: Vec::new(),
            unreadable_globs: Vec::new(),
            max_processes: 0,
            max_memory_mb: 0,
            cpu_seconds: 0,
        }
    }
}

impl SecurityProfile {
    /// 所有显式配置的可写根；cwd 由工具在运行时补上。
    #[must_use]
    pub fn explicit_writable_roots(&self) -> &[PathBuf] {
        &self.writable_roots
    }

    /// 网络是否收紧到 allowlist 代理。
    #[must_use]
    pub fn network_allowlisted(&self) -> bool {
        self.network && !self.network_allow.is_empty()
    }
}

/// 一个 MCP server 的不可变配置引用。
/// AgentSpec 只存 secret 变量名（`env_from_parent`），不存密钥值；
/// `env` 仅用于非敏感字面量，会进入 content_hash。
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpServerRef {
    /// 模型可见工具前缀 `mcp__{name}__` 的来源；只允许 `[A-Za-z0-9_-]`。
    pub name: String,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    /// 非敏感字面量环境变量；敏感值必须用 `env_from_parent`。
    /// 注意 `args` 会出现在 Debug 输出，密钥同样不能放在参数里。
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// 启动时从父进程读取的环境变量名；只存名字，不存值。
    #[serde(default)]
    pub env_from_parent: Vec<String>,
    #[serde(default)]
    pub cwd: Option<PathBuf>,
}

impl fmt::Debug for McpServerRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // 即使调用方误把密钥放进 env，也不能通过 Debug 进日志/事件。
        f.debug_struct("McpServerRef")
            .field("name", &self.name)
            .field("command", &self.command)
            .field("args", &self.args)
            .field("env_keys", &self.env.keys().collect::<Vec<_>>())
            .field("env_from_parent", &self.env_from_parent)
            .field("cwd", &self.cwd)
            .finish()
    }
}

/// skill 发现与 prompt 预算；正文不进入 AgentSpec。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillPolicy {
    /// 按优先级排序的 skill root；目录内 `<name>/SKILL.md`。
    #[serde(default)]
    pub roots: Vec<PathBuf>,
    /// 允许的 skill 名；空表示全部发现项可用。
    #[serde(default)]
    pub allow: Vec<String>,
    /// prompt index 字符预算；0 表示使用 skills crate 的默认值。
    #[serde(default)]
    pub max_index_chars: usize,
}

impl SkillPolicy {
    #[must_use]
    pub fn is_configured(&self) -> bool {
        !self.roots.is_empty()
    }
}

/// code mode 开关与嵌套工具 allowlist。
/// 预算与沙箱实现由 openbot-js 提供；这里只存储策略。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeModePolicy {
    #[serde(default)]
    pub enabled: bool,
    /// 脚本可经 `tools.call` 调用的工具名；空表示纯计算。
    #[serde(default)]
    pub tools: Vec<String>,
}

/// 不可变、版本化的 Agent 定义。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentSpec {
    pub id: AgentId,
    pub version: u32,
    pub content_hash: String,
    pub model: ModelRef,
    pub prompt: PromptPlan,
    pub tools: ToolPolicy,
    /// MCP server 配置；连接由组合根建立，spec 本身不持有进程/连接。
    #[serde(default)]
    pub mcp: Vec<McpServerRef>,
    /// skills 配置；索引在 ResolvedAgent 中按此快照建立。
    #[serde(default)]
    pub skills: SkillPolicy,
    /// code mode 策略；exec 工具由组合根按此注册。
    #[serde(default)]
    pub code_mode: CodeModePolicy,
    pub limits: AgentLimits,
    pub security: SecurityProfile,
    pub metadata: BTreeMap<String, String>,
}

impl AgentSpec {
    #[must_use]
    pub fn new(id: AgentId, version: u32, model: ModelRef, prompt: PromptPlan) -> Self {
        let mut spec = Self {
            id,
            version,
            content_hash: String::new(),
            model,
            prompt,
            tools: ToolPolicy::default(),
            mcp: Vec::new(),
            skills: SkillPolicy::default(),
            code_mode: CodeModePolicy::default(),
            limits: AgentLimits::default(),
            security: SecurityProfile::default(),
            metadata: BTreeMap::new(),
        };
        spec.content_hash = spec.compute_content_hash();
        spec
    }

    #[must_use]
    pub fn with_mcp(mut self, mcp: Vec<McpServerRef>) -> Self {
        self.mcp = mcp;
        self.content_hash = self.compute_content_hash();
        self
    }

    #[must_use]
    pub fn with_skills(mut self, skills: SkillPolicy) -> Self {
        self.skills = skills;
        self.content_hash = self.compute_content_hash();
        self
    }

    #[must_use]
    pub fn with_code_mode(mut self, code_mode: CodeModePolicy) -> Self {
        self.code_mode = code_mode;
        self.content_hash = self.compute_content_hash();
        self
    }

    #[must_use]
    pub fn with_tools(mut self, tools: ToolPolicy) -> Self {
        self.tools = tools;
        self.content_hash = self.compute_content_hash();
        self
    }

    #[must_use]
    pub fn with_limits(mut self, limits: AgentLimits) -> Self {
        self.limits = limits;
        self.content_hash = self.compute_content_hash();
        self
    }

    #[must_use]
    pub fn with_security(mut self, security: SecurityProfile) -> Self {
        self.security = security;
        self.content_hash = self.compute_content_hash();
        self
    }

    #[must_use]
    pub fn with_metadata(mut self, metadata: BTreeMap<String, String>) -> Self {
        self.metadata = metadata;
        self.content_hash = self.compute_content_hash();
        self
    }

    #[must_use]
    pub fn agent_ref(&self) -> AgentRef {
        AgentRef::new(self.id.clone(), self.version)
    }

    /// 内容哈希覆盖所有语义字段；修改后必须重新计算，validate 会拒绝漂移。
    #[must_use]
    pub fn compute_content_hash(&self) -> String {
        let mut canonical = self.clone();
        canonical.content_hash.clear();
        // 白/黑名单是集合语义，排序后哈希，避免顺序造成假版本。
        canonical.tools.allow.sort();
        canonical.tools.deny.sort();
        // server 顺序不影响能力；按 name 排序避免配置重排产生假版本。
        canonical
            .mcp
            .sort_by(|left, right| left.name.cmp(&right.name));
        for server in &mut canonical.mcp {
            server.env_from_parent.sort();
        }
        // allow 是集合语义；roots 顺序代表优先级，不排序。
        canonical.skills.allow.sort();
        canonical.code_mode.tools.sort();
        let bytes = serde_json::to_vec(&canonical).unwrap_or_default();
        let digest = Sha256::digest(bytes);
        digest
            .iter()
            .fold(String::with_capacity(64), |mut out, byte| {
                use std::fmt::Write as _;
                let _ = write!(out, "{byte:02x}");
                out
            })
    }

    /// 注册时校验；失败必须拒绝注册，不能带病运行。
    pub fn validate(&self) -> Result<(), SpecError> {
        if self.version == 0 {
            return Err(SpecError::new("agent version must be >= 1"));
        }
        if self.model.provider.trim().is_empty() || self.model.model.trim().is_empty() {
            return Err(SpecError::new("model provider and name must be non-empty"));
        }
        if self.limits.max_steps == 0 {
            return Err(SpecError::new("max_steps must be > 0"));
        }
        if self.limits.max_tool_calls == 0 {
            return Err(SpecError::new("max_tool_calls must be > 0"));
        }
        if self.limits.turn_timeout_ms == 0 {
            return Err(SpecError::new("turn_timeout_ms must be > 0"));
        }
        for name in self.tools.allow.iter().chain(self.tools.deny.iter()) {
            if name.trim().is_empty() {
                return Err(SpecError::new("tool names must be non-empty"));
            }
        }
        let mut mcp_names = HashSet::new();
        for server in &self.mcp {
            if server.name.trim().is_empty() {
                return Err(SpecError::new("mcp server name must be non-empty"));
            }
            if !server.name.chars().all(|character| {
                character.is_ascii_alphanumeric() || matches!(character, '_' | '-')
            }) {
                return Err(SpecError::new(format!(
                    "mcp server name `{}` must match [A-Za-z0-9_-]",
                    server.name
                )));
            }
            if !mcp_names.insert(server.name.clone()) {
                return Err(SpecError::new(format!(
                    "duplicate mcp server name `{}`",
                    server.name
                )));
            }
            if server.command.trim().is_empty() {
                return Err(SpecError::new(format!(
                    "mcp server `{}` command must be non-empty",
                    server.name
                )));
            }
            let mut env_names = HashSet::new();
            for key in server.env.keys() {
                if key.trim().is_empty() {
                    return Err(SpecError::new(format!(
                        "mcp server `{}` has an empty env name",
                        server.name
                    )));
                }
                env_names.insert(key.clone());
            }
            for key in &server.env_from_parent {
                if key.trim().is_empty() {
                    return Err(SpecError::new(format!(
                        "mcp server `{}` has an empty env_from_parent name",
                        server.name
                    )));
                }
                if !env_names.insert(key.clone()) {
                    return Err(SpecError::new(format!(
                        "mcp server `{}` configures env `{key}` twice",
                        server.name
                    )));
                }
            }
        }
        let mut roots = HashSet::new();
        for root in &self.skills.roots {
            if root.as_os_str().is_empty() {
                return Err(SpecError::new("skill root must be non-empty"));
            }
            if !roots.insert(root.clone()) {
                return Err(SpecError::new(format!(
                    "duplicate skill root `{}`",
                    root.display()
                )));
            }
        }
        let mut allowed_skills = HashSet::new();
        for name in &self.skills.allow {
            if name.trim().is_empty() {
                return Err(SpecError::new("skill names must be non-empty"));
            }
            if !allowed_skills.insert(name.clone()) {
                return Err(SpecError::new(format!("duplicate allowed skill `{name}`")));
            }
        }
        if !self.skills.allow.is_empty() && self.skills.roots.is_empty() {
            return Err(SpecError::new(
                "skills.allow requires at least one skills root",
            ));
        }
        let mut code_mode_tools = HashSet::new();
        for name in &self.code_mode.tools {
            if name.trim().is_empty() {
                return Err(SpecError::new("code_mode tool names must be non-empty"));
            }
            if !code_mode_tools.insert(name.clone()) {
                return Err(SpecError::new(format!("duplicate code_mode tool `{name}`")));
            }
        }
        if !self.code_mode.enabled && !self.code_mode.tools.is_empty() {
            return Err(SpecError::new("code_mode.tools requires code_mode.enabled"));
        }
        for name in &self.code_mode.tools {
            if !self.tools.allows(name) {
                return Err(SpecError::new(format!(
                    "code_mode tool `{name}` is not allowed by the tools policy"
                )));
            }
        }
        let expected = self.compute_content_hash();
        if self.content_hash != expected {
            return Err(SpecError::new(format!(
                "content_hash mismatch: expected {expected}, got {}",
                self.content_hash
            )));
        }
        Ok(())
    }
}

/// Session 归属；owner 只决定 UI/记忆/审批归属，不改变 Supervisor 的生命周期所有权。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SessionOwner {
    #[default]
    User,
    Project {
        project_id: ProjectId,
    },
    Bot {
        bot_id: BotId,
    },
    System,
}

/// Session 创建参数；agent 版本在此固定，不随 registry 漂移。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionSpec {
    pub agent: AgentRef,
    pub cwd: PathBuf,
    /// 会话级模型覆盖；None 表示跟随 AgentSpec.model。
    /// 新会话在创建时显式写入当时的默认模型，避免后续默认切换改变存量会话。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelRef>,
    pub metadata: BTreeMap<String, String>,
    /// 网关幂等键：同一 key 重复 EnsureSession 返回同一 session。
    pub client_key: Option<String>,
    /// 归属；默认是使用者自己的会话。
    #[serde(default)]
    pub owner: SessionOwner,
    /// 用户可读会话名；None 表示由 UI 按时间/首条消息生成。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// 所属项目；None 表示自由会话。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<ProjectId>,
}

impl SessionSpec {
    #[must_use]
    pub fn new(agent: AgentRef, cwd: PathBuf) -> Self {
        Self {
            agent,
            cwd,
            model: None,
            metadata: BTreeMap::new(),
            client_key: None,
            owner: SessionOwner::User,
            name: None,
            project_id: None,
        }
    }

    #[must_use]
    pub fn with_model(mut self, model: ModelRef) -> Self {
        self.model = Some(model);
        self
    }

    #[must_use]
    pub fn with_client_key(mut self, key: impl Into<String>) -> Self {
        self.client_key = Some(key.into());
        self
    }

    #[must_use]
    pub fn with_owner(mut self, owner: SessionOwner) -> Self {
        self.owner = owner;
        self
    }

    #[must_use]
    pub fn with_name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    #[must_use]
    pub fn with_project(mut self, project: ProjectId) -> Self {
        self.project_id = Some(project);
        self
    }
}

/// Session 生命周期；恢复期只允许读历史，不接收新 turn。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionStatus {
    Creating,
    Active,
    Idle,
    Draining,
    Archived,
    Recovering,
    Failed,
}

/// 目录记录；重启后据此重建 session。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionRecord {
    pub id: SessionId,
    pub spec: SessionSpec,
    pub status: SessionStatus,
    pub created_at_ms: u64,
}

/// 项目：一组会话的归属；`root_path` 是该项目的默认工作目录。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectRecord {
    pub id: ProjectId,
    pub name: String,
    pub root_path: PathBuf,
    /// 项目可选开启记忆；开启后属于该项目的会话会注入并写入 Project scope。
    #[serde(default)]
    pub memory_enabled: bool,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
}

/// 定义校验错误。
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct SpecError {
    message: String,
}

impl SpecError {
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

#[cfg(test)]
#[path = "spec_test.rs"]
mod tests;
