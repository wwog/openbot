//! 组合根：读取配置、构造 provider/tools/store，装配 Supervisor 与 Gateway。
//! 只在这里绑定具体实现；actors/gateway 不依赖 server。

pub mod config;
pub mod mcp_tools;
pub mod mock_provider;
pub mod prompt;
pub mod providers;
pub mod supervisord;

use std::path::PathBuf;
use std::sync::Arc;

use axum::Router;
use kameo::actor::{ActorRef, Spawn};
use openbot_a2a::{
    A2aEdgeConfig, A2aService, AgentCard, FileTaskStore, RateLimitConfig, SharedTaskStore,
    agent_card, router_with_config, with_bearer_auth,
};
use openbot_actors::bot::{BotActorConfig, BotBus};
use openbot_actors::bus::EventBus;
use openbot_actors::session::{SessionConfig, WorkerConfig};
use openbot_actors::supervisor::{SupervisorActor, SupervisorBots, SupervisorInit};
use openbot_core::{AgentRef, AgentSpec, BotId};
use openbot_gateway::{BotGateway, GatewayState, ServerInfo, router};
use openbot_gateway::settings_store::SettingsStore;
use openbot_memory::FileMemoryStore;
use openbot_skills::SkillIndex;
use openbot_store::{
    FileBindingStore, FileBotThreadLog, FileConversationStore, FileSessionLog,
    FileSessionRecordStore, ProjectStore, SessionLog, SessionRecordStore, SharedBotRegistry,
    SharedBotThreadLog, SharedBotThreadStore, SqliteStore,
};
use openbot_tools::ToolRegistry;

use crate::config::ServerConfig;
use crate::mcp_tools::McpStartupReport;
use crate::providers::{
    ProviderError, build_agent, build_bot_spec, build_default_bot_profile, build_tools,
};

/// 组装完成的服务器组件；bin 只需要 router。
pub struct ServerApp {
    pub router: Router,
    pub supervisor: ActorRef<SupervisorActor>,
    pub bus: EventBus,
    pub log: Arc<dyn SessionLog>,
    pub default_agent: AgentRef,
    pub bot_bus: BotBus,
    /// 启动期 MCP 连接结果；供组合方观测降级。
    pub mcp: McpStartupReport,
    /// 启动期扫描的 skills 索引；issues 可观测。
    pub skills: Arc<SkillIndex>,
    /// 统一工具目录（含 MCP/skills/exec）；供组合方观测与执行。
    pub tools: Arc<ToolRegistry>,
}

/// A2A 组合参数；TaskStore 由组合根提供。
#[derive(Clone)]
pub struct A2aConfig {
    pub tasks: SharedTaskStore,
    pub card: AgentCard,
    pub edge: A2aEdgeConfig,
}

/// 组合错误；不包含密钥。
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ServerError {
    #[error("failed to create data directory: {0}")]
    DataDir(String),
    #[error("failed to load session records: {0}")]
    Records(String),
    #[error("failed to load ui settings: {0}")]
    Settings(String),
    #[error(transparent)]
    Provider(#[from] ProviderError),
}

/// 从 ServerConfig 构造完整应用（文件存储）。
pub async fn compose(config: &ServerConfig) -> Result<ServerApp, ServerError> {
    tokio::fs::create_dir_all(&config.data_dir)
        .await
        .map_err(|error| ServerError::DataDir(error.to_string()))?;
    let settings = Arc::new(
        SettingsStore::load(
            config.data_dir.join("ui-settings.json"),
            SettingsStore::seed(
                &config.model_provider,
                &provider_display_name(&config.model_provider),
                api_from_protocol(config.protocol.as_str()),
                &config.base_url,
                &config.model,
                Some(config.api_key_env.clone()),
            ),
        )
        .map_err(|error| ServerError::Settings(error.to_string()))?,
    );
    let selected = settings.selected_model();
    let (agent, providers) = build_agent(config, selected.as_ref())?;
    let bot_spec = build_bot_spec(config, agent.agent_ref(), selected.as_ref());
    let skills = Arc::new(SkillIndex::load_roots(&config.skill_roots));
    let built_tools = build_tools(config, &agent.mcp, skills.clone(), &agent.code_mode).await?;
    tokio::fs::create_dir_all(&config.data_dir)
        .await
        .map_err(|error| ServerError::DataDir(error.to_string()))?;
    let log: Arc<dyn SessionLog> = Arc::new(FileSessionLog::new(&config.data_dir));
    // 事件仍在 JSONL；SQLite 只做目录/名称/项目索引，避免启动扫目录。
    let store = Arc::new(
        SqliteStore::open(config.data_dir.join("openbot.db"))
            .map_err(|error| ServerError::Records(error.to_string()))?,
    );
    // 一次性导入旧版 record.json；已有 id 不覆盖。
    for legacy in FileSessionRecordStore::new(&config.data_dir)
        .list()
        .await
        .map_err(|error| ServerError::Records(error.to_string()))?
    {
        if store
            .get(&legacy.id)
            .await
            .map_err(|error| ServerError::Records(error.to_string()))?
            .is_none()
        {
            store
                .put(&legacy)
                .await
                .map_err(|error| ServerError::Records(error.to_string()))?;
        }
    }
    let records: Arc<dyn SessionRecordStore> = store.clone();
    let projects: Arc<dyn ProjectStore> = store.clone();
    let bot_threads: SharedBotThreadStore = store.clone();
    let bot_thread_log: SharedBotThreadLog = Arc::new(FileBotThreadLog::new(
        config.data_dir.join("bot_threads"),
        bot_threads.clone(),
    ));
    let bot_registry: SharedBotRegistry = store;
    let default_bot = build_default_bot_profile(config, agent.agent_ref());
    if bot_registry
        .get(&default_bot.id)
        .await
        .map_err(|error| ServerError::Records(error.to_string()))?
        .is_none()
    {
        bot_registry
            .register(default_bot)
            .await
            .map_err(|error| ServerError::Records(error.to_string()))?;
    }
    let card = agent_card(
        "OpenBot",
        "OpenBot coding agent",
        format!("http://{}/a2a", config.bind),
        env!("CARGO_PKG_VERSION"),
    );
    let card = if config.a2a_token.is_some() {
        with_bearer_auth(card)
    } else {
        card
    };
    let rate_limit = (config.a2a_rate_limit > 0 && config.a2a_rate_window_ms > 0).then(|| {
        RateLimitConfig::new(
            config.a2a_rate_limit,
            std::time::Duration::from_millis(config.a2a_rate_window_ms),
        )
    });
    let a2a = A2aConfig {
        tasks: Arc::new(FileTaskStore::new(&config.data_dir)),
        card,
        edge: A2aEdgeConfig {
            bearer_token: config.a2a_token.clone(),
            rate_limit,
        },
    };
    let bot_bus = BotBus::default();
    let bots = SupervisorBots {
        bus: bot_bus.clone(),
        bindings: Arc::new(FileBindingStore::new(&config.data_dir)),
        conversations: Arc::new(FileConversationStore::new(&config.data_dir)),
        threads: bot_threads,
        thread_log: bot_thread_log,
        chain: Arc::new(openbot_actors::bot::profile::ChainLedger::new()),
        memory: Arc::new(FileMemoryStore::new(&config.data_dir)),
        config: BotActorConfig::default(),
        specs: vec![bot_spec],
    };
    let server_info = match &selected {
        Some(model) => ServerInfo {
            provider: model.provider.clone(),
            model: model.model.clone(),
            protocol: protocol_label(&model.api).to_owned(),
            base_url: model.base_url.clone(),
            api_key_configured: true,
            workspace: config.workspace.display().to_string(),
            agent: format!("{}/v{}", config.agent_id, config.agent_version),
        },
        None => ServerInfo {
            provider: config.model_provider.clone(),
            model: config.model.clone(),
            protocol: config.protocol.as_str().to_owned(),
            base_url: config.base_url.clone(),
            // 只暴露是否配置，密钥值不离开进程；mock 不需要 key。
            api_key_configured: config.model_provider == "mock"
                || std::env::var(&config.api_key_env)
                    .map(|value| !value.trim().is_empty())
                    .unwrap_or(false),
            workspace: config.workspace.display().to_string(),
            agent: format!("{}/v{}", config.agent_id, config.agent_version),
        },
    };
    compose_with(
        agent,
        Arc::new(providers),
        Arc::new(built_tools.registry),
        log,
        records,
        projects,
        EventBus::default(),
        config.workspace.clone(),
        session_config(config),
        bots,
        config.admin_token.clone(),
        a2a,
        Some(bot_registry),
        Some(server_info),
        Some(settings),
    )
    .await
    .map(|mut app| {
        app.mcp = built_tools.mcp;
        app.skills = skills;
        app
    })
}

/// 组合入口；测试可注入内存 store/fake provider。
#[allow(clippy::too_many_arguments)]
pub async fn compose_with(
    agent: AgentSpec,
    providers: Arc<dyn openbot_actors::agent::ProviderResolver>,
    tools: Arc<ToolRegistry>,
    log: Arc<dyn SessionLog>,
    records: Arc<dyn SessionRecordStore>,
    projects: Arc<dyn ProjectStore>,
    bus: EventBus,
    default_cwd: PathBuf,
    session: SessionConfig,
    bots: SupervisorBots,
    admin_token: Option<String>,
    a2a: A2aConfig,
    bot_registry: Option<SharedBotRegistry>,
    server_info: Option<ServerInfo>,
    settings: Option<Arc<SettingsStore>>,
) -> Result<ServerApp, ServerError> {
    let initial_records = records
        .list()
        .await
        .map_err(|error| ServerError::Records(error.to_string()))?;
    let default_agent = agent.agent_ref();
    let app_tools = tools.clone();
    let default_bot_id = bots
        .specs
        .first()
        .map(|spec| spec.id.clone())
        .unwrap_or_else(|| BotId::from_string("router"));
    let bot_bus = bots.bus.clone();
    let bot_conversations = bots.conversations.clone();
    let bot_memory = bots.memory.clone();
    // Gateway 与 Supervisor 必须共享同一个参与者目录和日志，否则线程创建/校验会分叉。
    let bot_threads = bots.threads.clone();
    let bot_thread_log = bots.thread_log.clone();
    let supervisor = SupervisorActor::spawn(SupervisorInit {
        log: log.clone(),
        records,
        bus: bus.clone(),
        clock: Arc::new(openbot_core::SystemClock),
        providers,
        tools,
        config: session,
        initial_agents: vec![agent],
        initial_records,
        bots,
    });
    let a2a_service = A2aService::new(
        supervisor.clone(),
        log.clone(),
        bus.clone(),
        a2a.tasks,
        Arc::new(openbot_core::SystemClock),
        default_agent.clone(),
        default_cwd.clone(),
        a2a.card,
    );
    let state = GatewayState::new(
        supervisor.clone(),
        log.clone(),
        bus.clone(),
        default_agent.clone(),
        default_cwd,
    )
    .with_bot(BotGateway {
        bus: bot_bus.clone(),
        default_bot_id,
        conversations: bot_conversations,
    })
    .with_projects(projects)
    .with_bot_registry(bot_registry)
    .with_bot_memory(Some(bot_memory))
    .with_bot_threads(Some(bot_threads))
    .with_bot_thread_log(Some(bot_thread_log))
    .with_admin_token(admin_token)
    .with_settings(settings);
    let state = match server_info {
        Some(info) => state.with_server_info(info),
        None => state,
    };
    Ok(ServerApp {
        router: router(state).merge(router_with_config(a2a_service, a2a.edge)),
        supervisor,
        bus,
        log,
        default_agent,
        bot_bus,
        mcp: McpStartupReport::default(),
        skills: Arc::new(SkillIndex::default()),
        tools: app_tools,
    })
}

/// 把服务器配置映射成 session 运行参数。
#[must_use]
pub fn session_config(config: &ServerConfig) -> SessionConfig {
    SessionConfig {
        max_queue_depth: 32,
        approval_timeout_ms: config.approval_timeout_ms,
        worker: WorkerConfig::default(),
    }
}

/// 设置文件里存的 API 类型；与前端下拉一致。
fn api_from_protocol(protocol: &str) -> &'static str {
    match protocol {
        "responses" => "responses",
        "messages" => "anthropic",
        _ => "chat",
    }
}

/// 反向映射：设置页展示的协议标签。
fn protocol_label(api: &str) -> &'static str {
    match api {
        "responses" => "responses",
        "anthropic" => "messages",
        _ => "chat_completions",
    }
}

/// 种子供应商的展示名；未知 id 只做首字母大写，不引入额外配置。
fn provider_display_name(id: &str) -> String {
    match id {
        "deepseek" => "DeepSeek".to_owned(),
        "openai" => "OpenAI".to_owned(),
        "anthropic" => "Anthropic".to_owned(),
        "mock" => "Mock".to_owned(),
        other => {
            let mut chars = other.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => "Provider".to_owned(),
            }
        }
    }
}
