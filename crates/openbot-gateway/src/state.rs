//! 网关共享状态：Supervisor 句柄、日志回放、事件总线、默认 Agent。
//! 不持有业务状态；所有命令转发给 actor。

use std::path::PathBuf;
use std::sync::Arc;

use kameo::actor::ActorRef;
use openbot_actors::bot::BotBus;
use openbot_actors::bot::profile::ProfileBotBus;
use openbot_actors::bus::EventBus;
use openbot_actors::supervisor::SupervisorActor;
use openbot_core::{AgentRef, BotId};
use openbot_memory::SharedMemoryStore;
use openbot_store::{
    ConversationStore, ProjectStore, SessionLog, SharedBotRegistry, SharedBotThreadLog,
    SharedBotThreadStore,
};
use serde::Serialize;

use crate::config_store::ConfigStore;
use crate::models_config::ModelRegistry;

/// 服务器启动配置的只读摘要；用于设置页展示当前供应商。
/// 只暴露展示字段，密钥值永远不进入这里。
#[derive(Clone, Debug, Serialize)]
pub struct ServerInfo {
    pub provider: String,
    pub model: String,
    pub protocol: String,
    pub base_url: String,
    pub api_key_configured: bool,
    pub workspace: String,
    pub agent: String,
}

/// Bot 网关依赖；未配置时 Bot 路由返回 404。
#[derive(Clone)]
pub struct BotGateway {
    pub bus: BotBus,
    pub default_bot_id: BotId,
    pub conversations: Arc<dyn ConversationStore>,
}

/// 网关状态；克隆成本低。
#[derive(Clone)]
pub struct GatewayState {
    pub supervisor: ActorRef<SupervisorActor>,
    pub log: Arc<dyn SessionLog>,
    pub bus: EventBus,
    pub default_agent: AgentRef,
    pub default_cwd: PathBuf,
    pub max_message_chars: usize,
    pub bot: Option<BotGateway>,
    /// 设置后 /admin/* 需要 `Authorization: Bearer <token>`。
    pub admin_token: Option<String>,
    /// 项目目录；未配置时 /api/projects 返回 503。
    pub projects: Option<Arc<dyn ProjectStore>>,
    /// Bot Profile 目录；未配置时 /api/bots CRUD 返回 503。
    pub bot_registry: Option<SharedBotRegistry>,
    /// Profile Bot 实时事件总线；网关内共享。
    pub profile_bus: ProfileBotBus,
    /// Bot 记忆；使用者可读，端点未配置时返回 503。
    pub bot_memory: Option<SharedMemoryStore>,
    /// BotThread 参与者目录；必须与 Supervisor 使用同一实例。
    pub bot_threads: Option<SharedBotThreadStore>,
    /// BotThread durable 日志；读取端点与 ThreadStarted 写入使用同一实例。
    pub bot_thread_log: Option<SharedBotThreadLog>,
    /// 启动配置摘要；未注入时 /api/server 返回 503。
    pub server_info: Option<ServerInfo>,
    /// 模型注册表；未注入时设置相关端点返回 503。
    pub models: Option<Arc<ModelRegistry>>,
    /// 应用配置；未注入时 /api/config 返回 503。
    pub config: Option<Arc<ConfigStore>>,
}

impl GatewayState {
    #[must_use]
    pub fn new(
        supervisor: ActorRef<SupervisorActor>,
        log: Arc<dyn SessionLog>,
        bus: EventBus,
        default_agent: AgentRef,
        default_cwd: PathBuf,
    ) -> Self {
        Self {
            supervisor,
            log,
            bus,
            default_agent,
            default_cwd,
            max_message_chars: 200_000,
            bot: None,
            admin_token: None,
            projects: None,
            bot_registry: None,
            profile_bus: ProfileBotBus::default(),
            bot_memory: None,
            bot_threads: None,
            bot_thread_log: None,
            server_info: None,
            models: None,
            config: None,
        }
    }

    #[must_use]
    pub fn with_projects(mut self, projects: Arc<dyn ProjectStore>) -> Self {
        self.projects = Some(projects);
        self
    }

    #[must_use]
    pub fn with_bot_registry(mut self, registry: Option<SharedBotRegistry>) -> Self {
        self.bot_registry = registry;
        self
    }

    pub fn bot_registry(&self) -> Result<&SharedBotRegistry, crate::error::ApiError> {
        self.bot_registry
            .as_ref()
            .ok_or_else(|| crate::error::ApiError::unavailable("Bot 目录未配置"))
    }

    #[must_use]
    pub fn with_bot_memory(mut self, memory: Option<SharedMemoryStore>) -> Self {
        self.bot_memory = memory;
        self
    }

    pub fn bot_memory(&self) -> Result<&SharedMemoryStore, crate::error::ApiError> {
        self.bot_memory
            .as_ref()
            .ok_or_else(|| crate::error::ApiError::unavailable("Bot 记忆未配置"))
    }

    #[must_use]
    pub fn with_bot_threads(mut self, threads: Option<SharedBotThreadStore>) -> Self {
        self.bot_threads = threads;
        self
    }

    pub fn bot_threads(&self) -> Result<&SharedBotThreadStore, crate::error::ApiError> {
        self.bot_threads
            .as_ref()
            .ok_or_else(|| crate::error::ApiError::unavailable("BotThread 目录未配置"))
    }

    #[must_use]
    pub fn with_bot_thread_log(mut self, log: Option<SharedBotThreadLog>) -> Self {
        self.bot_thread_log = log;
        self
    }

    #[must_use]
    pub fn with_server_info(mut self, info: ServerInfo) -> Self {
        self.server_info = Some(info);
        self
    }

    #[must_use]
    pub fn with_models(mut self, models: Option<Arc<ModelRegistry>>) -> Self {
        self.models = models;
        self
    }

    #[must_use]
    pub fn with_config(mut self, config: Option<Arc<ConfigStore>>) -> Self {
        self.config = config;
        self
    }

    /// 当前启动摘要；默认模型从注册表实时读取，避免设置页保存后仍显示旧值。
    #[must_use]
    pub fn current_server_info(&self) -> Option<ServerInfo> {
        let mut info = self.server_info.clone()?;
        let models = self.models.as_ref()?;
        let Some(default) = models.effective_default() else {
            return Some(info);
        };
        let file = models.file();
        let Some(provider) = file
            .providers
            .iter()
            .find(|provider| provider.id == default.provider)
        else {
            return Some(info);
        };
        info.provider = default.provider;
        info.model = default.model;
        info.protocol = protocol_label(&provider.api).to_owned();
        info.base_url = provider.base_url.clone();
        info.api_key_configured = !provider.api_key.trim().is_empty();
        Some(info)
    }

    pub fn bot_thread_log(&self) -> Result<&SharedBotThreadLog, crate::error::ApiError> {
        self.bot_thread_log
            .as_ref()
            .ok_or_else(|| crate::error::ApiError::unavailable("BotThread 日志未配置"))
    }

    pub fn projects(&self) -> Result<&Arc<dyn ProjectStore>, crate::error::ApiError> {
        self.projects
            .as_ref()
            .ok_or_else(|| crate::error::ApiError::unavailable("项目目录未配置"))
    }

    #[must_use]
    pub fn with_admin_token(mut self, token: Option<String>) -> Self {
        self.admin_token = token;
        self
    }

    #[must_use]
    pub fn with_bot(mut self, bot: BotGateway) -> Self {
        self.bot = Some(bot);
        self
    }

    pub fn bot(&self) -> Result<&BotGateway, crate::error::ApiError> {
        self.bot
            .as_ref()
            .ok_or_else(|| crate::error::ApiError::not_found("Bot 网关未配置"))
    }
}

/// 设置页展示的协议标签；与 models.json 的 api 值双向对应。
fn protocol_label(api: &str) -> &'static str {
    match api {
        "responses" => "responses",
        "anthropic" => "messages",
        _ => "chat_completions",
    }
}
