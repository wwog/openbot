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
use openbot_gateway::{BotGateway, GatewayState, router};
use openbot_memory::FileMemoryStore;
use openbot_skills::SkillIndex;
use openbot_store::{
    FileBindingStore, FileConversationStore, FileSessionLog, FileSessionRecordStore, SessionLog,
    SessionRecordStore,
};
use openbot_tools::ToolRegistry;

use crate::config::ServerConfig;
use crate::mcp_tools::McpStartupReport;
use crate::providers::{ProviderError, build_agent, build_bot_spec, build_tools};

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
    #[error(transparent)]
    Provider(#[from] ProviderError),
}

/// 从 ServerConfig 构造完整应用（文件存储）。
pub async fn compose(config: &ServerConfig) -> Result<ServerApp, ServerError> {
    let (agent, providers) = build_agent(config)?;
    let bot_spec = build_bot_spec(config, agent.agent_ref());
    let skills = Arc::new(SkillIndex::load_roots(&config.skill_roots));
    let built_tools = build_tools(config, &agent.mcp, skills.clone(), &agent.code_mode).await?;
    tokio::fs::create_dir_all(&config.data_dir)
        .await
        .map_err(|error| ServerError::DataDir(error.to_string()))?;
    let log: Arc<dyn SessionLog> = Arc::new(FileSessionLog::new(&config.data_dir));
    let records: Arc<dyn SessionRecordStore> =
        Arc::new(FileSessionRecordStore::new(&config.data_dir));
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
        memory: Arc::new(FileMemoryStore::new(&config.data_dir)),
        config: BotActorConfig::default(),
        specs: vec![bot_spec],
    };
    compose_with(
        agent,
        Arc::new(providers),
        Arc::new(built_tools.registry),
        log,
        records,
        EventBus::default(),
        config.workspace.clone(),
        session_config(config),
        bots,
        config.admin_token.clone(),
        a2a,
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
    bus: EventBus,
    default_cwd: PathBuf,
    session: SessionConfig,
    bots: SupervisorBots,
    admin_token: Option<String>,
    a2a: A2aConfig,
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
    .with_admin_token(admin_token);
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
