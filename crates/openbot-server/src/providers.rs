//! 组合根：从 ServerConfig 构造 AgentSpec、provider 和内置工具。
//! 密钥只从 env 读取一次，不进入 AgentSpec/事件/日志。
//! 启动时校验工具白名单，未知工具 fail fast。

use std::sync::Arc;
use std::time::Duration;

use openbot_actors::agent::StaticProviderResolver;
use openbot_gateway::settings_store::SelectedModel;
use openbot_core::{
    AgentId, AgentLimits, AgentRef, AgentSpec, BotId, BotLevel, BotProfile, BotScope, BotSpec,
    BotVisibility, CodeModePolicy, DiscoveryCard, McpServerRef, ModelRef, PromptPlan,
    SecurityProfile, SessionTemplate, SkillPolicy, ToolPolicy,
};
use openbot_js::{CodeMode, CodeModeConfig, EXEC_TOOL_NAME, ToolRegistryBridge, exec_tool};
use openbot_model::{ModelConfig, ModelProvider};
use openbot_model_grok::GrokModel;
use openbot_skills::SkillIndex;
use openbot_tools::{ShellTool, ToolRegistry, register_codex_tools};

use crate::config::ServerConfig;
use crate::mcp_tools::{McpStartupReport, McpToolConnector, StdioMcpConnector, register_mcp_tools};
use crate::mock_provider::{MockMode, mock_provider};

/// provider/agent 构造错误；不包含密钥值。
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ProviderError {
    #[error("environment variable {0} is not set")]
    MissingKey(String),
    #[error("failed to build model provider: {0}")]
    Model(String),
    #[error("invalid agent spec: {0}")]
    InvalidAgentSpec(String),
    #[error("tool {0} is not registered")]
    UnknownTool(String),
    #[error("skills are configured but `load_skill` is not enabled in OPENBOT_TOOLS")]
    SkillToolNotAllowed,
    #[error("code mode is enabled but `exec` is not enabled in OPENBOT_TOOLS")]
    CodeModeToolNotAllowed,
    #[error("code mode tool {0} is not registered")]
    UnknownCodeModeTool(String),
    #[error("code mode tool {0} is not enabled in OPENBOT_TOOLS")]
    CodeModeNestedToolNotAllowed(String),
    #[error("failed to register tool: {0}")]
    ToolRegistration(String),
}

/// provider 构造结果。
pub struct BuiltProvider {
    pub model: ModelRef,
    pub provider: Arc<dyn ModelProvider>,
}

/// 构造单个模型 provider；`selected` 是设置文件里的默认模型，优先于 env。
pub fn build_provider(
    config: &ServerConfig,
    selected: Option<&SelectedModel>,
) -> Result<BuiltProvider, ProviderError> {
    let (protocol, base_url, api_key, model_name, provider_id) = match selected {
        Some(selected) => (
            protocol_from_api(&selected.api),
            selected.base_url.clone(),
            selected.api_key.clone(),
            selected.model.clone(),
            selected.provider.clone(),
        ),
        None => {
            let api_key = std::env::var(&config.api_key_env)
                .map_err(|_| ProviderError::MissingKey(config.api_key_env.clone()))?;
            (
                config.protocol,
                config.base_url.clone(),
                api_key,
                config.model.clone(),
                config.model_provider.clone(),
            )
        }
    };
    if api_key.trim().is_empty() {
        return Err(ProviderError::MissingKey(config.api_key_env.clone()));
    }
    let mut model_config = ModelConfig::new(protocol, base_url, api_key, model_name.clone());
    model_config.max_tokens = Some(config.max_output_tokens);
    model_config.context_window = 128_000;
    model_config.idle_timeout = Duration::from_secs(60);
    model_config.total_timeout = Duration::from_millis(config.turn_timeout_ms.max(1_000));
    let provider =
        GrokModel::new(model_config).map_err(|error| ProviderError::Model(error.to_string()))?;
    Ok(BuiltProvider {
        model: ModelRef::new(provider_id, model_name),
        provider: Arc::new(provider),
    })
}

fn protocol_from_api(api: &str) -> openbot_model::ModelProtocol {
    match api {
        "responses" => openbot_model::ModelProtocol::Responses,
        "anthropic" => openbot_model::ModelProtocol::Messages,
        _ => openbot_model::ModelProtocol::ChatCompletions,
    }
}

/// 内置工具 + MCP 工具构建结果；`mcp` 必须可观测，不能只写日志。
#[derive(Debug)]
pub struct BuiltTools {
    pub registry: ToolRegistry,
    pub mcp: McpStartupReport,
}

/// 内置工具集：codex 默认工具 + 兼容旧配置的 `shell`。
fn builtin_registry() -> ToolRegistry {
    let mut registry = ToolRegistry::new();
    register_codex_tools(&mut registry).expect("codex default tool names are unique");
    // 旧配置仍可能写 `OPENBOT_TOOLS=shell,...`；不默认暴露，但保持可解析。
    registry
        .register(Arc::new(ShellTool::new()))
        .expect("shell tool name is unique");
    registry
}

/// 启动期构建：内置工具 + skills loader + AgentSpec.mcp 中配置的 MCP server。
pub async fn build_tools(
    config: &ServerConfig,
    mcp_servers: &[McpServerRef],
    skills: Arc<SkillIndex>,
    code_mode: &CodeModePolicy,
) -> Result<BuiltTools, ProviderError> {
    let connector = StdioMcpConnector::new(Duration::from_millis(config.mcp_timeout_ms));
    build_tools_with(config, mcp_servers, skills, code_mode, &connector).await
}

/// 可注入 connector 的构建入口；server 契约测试使用进程内 fake。
pub async fn build_tools_with(
    config: &ServerConfig,
    mcp_servers: &[McpServerRef],
    skills: Arc<SkillIndex>,
    code_mode: &CodeModePolicy,
    connector: &dyn McpToolConnector,
) -> Result<BuiltTools, ProviderError> {
    let mut registry = builtin_registry();
    let load_skill_allowed = config
        .allowed_tools
        .iter()
        .any(|name| name == openbot_skills::LOAD_SKILL_TOOL_NAME);
    if !skills.is_empty() && !load_skill_allowed {
        // prompt index 会告诉模型调用 load_skill；工具不可见会让 index 变成谎话。
        return Err(ProviderError::SkillToolNotAllowed);
    }
    if load_skill_allowed {
        // 即使当前目录没有 skill，也注册 loader；后续目录出现 skill 时无需重启配置。
        registry
            .register(openbot_skills::load_skill_tool(skills))
            .map_err(|error| ProviderError::ToolRegistration(error.to_string()))?;
    }
    let report = register_mcp_tools(&mut registry, mcp_servers, connector).await;

    if code_mode.enabled {
        if !config
            .allowed_tools
            .iter()
            .any(|name| name == EXEC_TOOL_NAME)
        {
            return Err(ProviderError::CodeModeToolNotAllowed);
        }
        // 嵌套 registry 只含显式 allowlist 的工具，且不含 exec，避免递归。
        let mut nested = ToolRegistry::new();
        for name in &code_mode.tools {
            if !config.allowed_tools.iter().any(|allowed| allowed == name) {
                // 不允许 code mode 越过 Agent 的工具策略获得额外能力。
                return Err(ProviderError::CodeModeNestedToolNotAllowed(name.clone()));
            }
            let tool = registry
                .get(name)
                .ok_or_else(|| ProviderError::UnknownCodeModeTool(name.clone()))?;
            nested
                .register(tool)
                .map_err(|error| ProviderError::ToolRegistration(error.to_string()))?;
        }
        let bridge = ToolRegistryBridge::new(Arc::new(nested), tokio::runtime::Handle::current());
        registry
            .register(exec_tool(
                CodeMode::new(CodeModeConfig::default()),
                Arc::new(bridge),
            ))
            .map_err(|error| ProviderError::ToolRegistration(error.to_string()))?;
    }

    // 有 server 降级时，允许 allowlist 中的 mcp__ 工具缺失（运行期不可见）；
    // 内置工具名仍然 fail fast，避免拼写错误静默通过。
    let degraded = report.is_degraded();
    for name in &config.allowed_tools {
        if registry.contains(name) {
            continue;
        }
        if degraded && name.starts_with(openbot_mcp::MCP_TOOL_PREFIX) {
            continue;
        }
        return Err(ProviderError::UnknownTool(name.clone()));
    }
    Ok(BuiltTools {
        registry,
        mcp: report,
    })
}

/// 构造默认 BotSpec；与 Agent 共用模型端点，路由只调用 emit_decision。
#[must_use]
pub fn build_bot_spec(
    config: &ServerConfig,
    agent: AgentRef,
    selected: Option<&SelectedModel>,
) -> BotSpec {
    let bot_id = std::env::var("OPENBOT_BOT_ID").unwrap_or_else(|_| "router".to_owned());
    let prompt = std::env::var("OPENBOT_BOT_PROMPT").unwrap_or_else(|_| {
        "你是 OpenBot 的前台路由器。只通过 emit_decision 工具做决定；不要执行工具，也不要伪造会话结果。"
            .to_owned()
    });
    BotSpec::new(
        BotId::from_string(bot_id),
        1,
        model_ref(config, selected),
        PromptPlan {
            system: vec![prompt],
            project_instructions: None,
        },
        agent,
        config.workspace.clone(),
    )
}

/// 构造启动时播种的默认 BotProfile；已存在时组合根不会覆盖。
#[must_use]
pub fn build_default_bot_profile(config: &ServerConfig, agent: AgentRef) -> BotProfile {
    let bot_id = std::env::var("OPENBOT_BOT_ID").unwrap_or_else(|_| "default".to_owned());
    let name = std::env::var("OPENBOT_BOT_NAME").unwrap_or_else(|_| "OpenBot".to_owned());
    let soul = std::env::var("OPENBOT_BOT_SOUL").unwrap_or_else(|_| {
        "你是 OpenBot 的默认 Bot。你可以发现其他 Bot、搜索 Session、读写自己的记忆，并把执行工作委派给 Session。"
            .to_owned()
    });
    let description = std::env::var("OPENBOT_BOT_DESCRIPTION")
        .unwrap_or_else(|_| "OpenBot 默认 Bot：负责发现、记忆和委派。".to_owned());
    let discovery = DiscoveryCard::new(description).unwrap_or(DiscoveryCard {
        description: "OpenBot default bot".to_owned(),
        tags: Vec::new(),
    });
    BotProfile::new(
        BotId::from_string(bot_id),
        1,
        name,
        soul,
        discovery,
        BotLevel::new(0),
        BotVisibility::Public,
        BotScope::default_scope(),
        agent,
        SessionTemplate::new(config.workspace.clone()),
    )
}

/// 构造 AgentSpec 并注册 provider；设置文件中的默认模型优先。
pub fn build_agent(
    config: &ServerConfig,
    selected: Option<&SelectedModel>,
) -> Result<(AgentSpec, StaticProviderResolver), ProviderError> {
    let model = model_ref(config, selected);
    let mut resolver = StaticProviderResolver::new();
    let use_mock = selected.map_or(config.model_provider == "mock", |selected| {
        selected.provider == "mock"
    });
    if use_mock {
        resolver.register(
            model.provider.clone(),
            model.model.clone(),
            mock_provider(MockMode::parse(&config.mock_mode)),
        );
    } else {
        let built = build_provider(config, selected)?;
        resolver.register(
            built.model.provider.clone(),
            built.model.model.clone(),
            built.provider,
        );
    }
    let spec = agent_spec(config, model);
    spec.validate()
        .map_err(|error| ProviderError::InvalidAgentSpec(error.to_string()))?;
    Ok((spec, resolver))
}

fn model_ref(config: &ServerConfig, selected: Option<&SelectedModel>) -> ModelRef {
    match selected {
        Some(selected) => ModelRef::new(selected.provider.clone(), selected.model.clone()),
        None if config.model_provider == "mock" => ModelRef::new("mock", "mock-model"),
        None => ModelRef::new(config.model_provider.clone(), config.model.clone()),
    }
}

/// 纯函数构造规范；测试可复用。
#[must_use]
pub fn agent_spec(config: &ServerConfig, model: ModelRef) -> AgentSpec {
    let security = SecurityProfile {
        sandbox: config.sandbox,
        network: config.network,
        network_allow: config.network_allow.clone(),
        writable_roots: config.writable_roots.clone(),
        readable_roots: Vec::new(),
        unreadable_globs: config.unreadable_globs.clone(),
        max_processes: config.max_processes,
        max_memory_mb: config.max_memory_mb,
        cpu_seconds: config.cpu_seconds,
    };
    let mut system = vec![config.system_prompt.clone()];
    system.push(crate::prompt::permissions_instructions(
        &security,
        &config.approval,
    ));
    AgentSpec::new(
        AgentId::from_string(config.agent_id.clone()),
        config.agent_version,
        model,
        PromptPlan {
            system,
            project_instructions: None,
        },
    )
    .with_tools(ToolPolicy {
        allow: config.allowed_tools.clone(),
        deny: Vec::new(),
        approval: config.approval.clone(),
    })
    .with_mcp(config.mcp_servers.clone())
    .with_skills(SkillPolicy {
        roots: config.skill_roots.clone(),
        allow: Vec::new(),
        max_index_chars: 0,
    })
    .with_code_mode(CodeModePolicy {
        enabled: config.code_mode,
        tools: config.code_mode_tools.clone(),
    })
    .with_security(security)
    .with_limits(AgentLimits {
        max_steps: config.max_steps,
        max_tool_calls: config.max_tool_calls,
        turn_timeout_ms: config.turn_timeout_ms,
        max_output_tokens: config.max_output_tokens,
        max_spawn_depth: config.max_spawn_depth,
    })
}

#[cfg(test)]
#[path = "providers_test.rs"]
mod tests;
