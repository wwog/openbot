//! 组合根：读取配置、构造 provider/tools/store，装配 Supervisor 与 Gateway。
//! 只在这里绑定具体实现；actors/gateway 不依赖 server。

pub mod config;
pub mod providers;

use std::path::PathBuf;
use std::sync::Arc;

use axum::Router;
use kameo::actor::{ActorRef, Spawn};
use openbot_actors::bus::EventBus;
use openbot_actors::session::{SessionConfig, WorkerConfig};
use openbot_actors::supervisor::{SupervisorActor, SupervisorInit};
use openbot_core::{AgentRef, AgentSpec};
use openbot_gateway::{GatewayState, router};
use openbot_store::{FileSessionLog, FileSessionRecordStore, SessionLog, SessionRecordStore};
use openbot_tools::ToolRegistry;

use crate::config::ServerConfig;
use crate::providers::{ProviderError, build_agent, build_tools};

/// 组装完成的服务器组件；bin 只需要 router。
pub struct ServerApp {
    pub router: Router,
    pub supervisor: ActorRef<SupervisorActor>,
    pub bus: EventBus,
    pub log: Arc<dyn SessionLog>,
    pub default_agent: AgentRef,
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
    let tools = build_tools(config)?;
    tokio::fs::create_dir_all(&config.data_dir)
        .await
        .map_err(|error| ServerError::DataDir(error.to_string()))?;
    let log: Arc<dyn SessionLog> = Arc::new(FileSessionLog::new(&config.data_dir));
    let records: Arc<dyn SessionRecordStore> =
        Arc::new(FileSessionRecordStore::new(&config.data_dir));
    compose_with(
        agent,
        Arc::new(providers),
        Arc::new(tools),
        log,
        records,
        EventBus::default(),
        config.workspace.clone(),
        session_config(config),
    )
    .await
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
) -> Result<ServerApp, ServerError> {
    let initial_records = records
        .list()
        .await
        .map_err(|error| ServerError::Records(error.to_string()))?;
    let default_agent = agent.agent_ref();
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
    });
    let state = GatewayState::new(
        supervisor.clone(),
        log.clone(),
        bus.clone(),
        default_agent.clone(),
        default_cwd,
    );
    Ok(ServerApp {
        router: router(state),
        supervisor,
        bus,
        log,
        default_agent,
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
