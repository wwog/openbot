//! Supervisor：目录、生命周期、session 创建/恢复。
//! 负责 Agent 注册、EnsureSession 幂等、懒启动 AgentActor、resume 目录。
//! 不处理 token、工具或会话内 turn 状态；这些在 SessionActor。

use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use kameo::actor::{Actor, ActorRef, Spawn};
use kameo::message::{Context, Message};
use kameo::reply::{DelegatedReply, ReplySender};
use openbot_core::{
    AgentRef, AgentSpec, ApprovalDecision, ApprovalId, BotId, BotProfile, BotSpec, BotSpecError,
    BotThread, BotThreadStatus, BotTurnId, CancelReason, Clock, ConversationId, ModelRef, NodeId,
    ProjectId, SessionId, SessionOwner, SessionRecord, SessionSpec, SessionStatus,
};
use openbot_memory::{MemoryStoreMemory, SharedMemoryStore};
use openbot_store::{
    BindingStore, ConversationStore, InMemoryBotThreadStore, MemoryBindingStore,
    MemoryBotThreadLog, MemoryConversationStore, SessionLog, SessionRecordStore, SharedBotRegistry,
    SharedBotThreadLog, SharedBotThreadStore,
};
use openbot_tools::ToolRegistry;

use crate::agent::{AgentActor, AgentCatalog, ProviderResolver, ResolvedAgent, spawn_agent_actor};
use crate::bot::profile::tools::BotMessenger;
use crate::bot::profile::{
    ActorConfig as ProfileBotActorConfig, ChainEnvelope, ChainLedger, Ingest as ProfileBotIngest,
    ParentStopped, ProfileBotActor, ProfileBotBus, ProfileBotInit, ProfileBotStop,
};
use crate::bot::{
    BotActor, BotActorConfig, BotBus, BotInit, BotServiceError, BotServices, BotSession,
};
use crate::bus::EventBus;
use crate::node::{NodePeer, RemoteSessionClient};
use crate::session::SessionHandle;
use crate::session::{
    ArchiveRequest, CancelRequest, DrainRequest, QueryRequest, RecoveredSession, SessionActor,
    SessionConfig, SessionInit, recover,
};

/// Supervisor 启动依赖；组合根提供具体实现。
pub struct SupervisorInit {
    pub log: Arc<dyn SessionLog>,
    pub records: Arc<dyn SessionRecordStore>,
    pub bus: EventBus,
    pub clock: Arc<dyn Clock>,
    pub providers: Arc<dyn ProviderResolver>,
    pub tools: Arc<ToolRegistry>,
    pub config: SessionConfig,
    /// 启动前已注册的 AgentSpec；恢复 session 需要它们。
    pub initial_agents: Vec<AgentSpec>,
    /// 目录记录；非 Archived 的 session 会在启动时恢复。
    pub initial_records: Vec<SessionRecord>,
    /// Bot 控制面依赖与初始 BotSpec。
    pub bots: SupervisorBots,
    /// 项目目录；Session 每 turn 读取 memory_enabled，切换后无需重启。
    pub projects: Option<Arc<dyn openbot_store::ProjectStore>>,
}

/// Bot 控制面依赖；默认内存实现，组合根可换文件实现。
#[derive(Clone)]
pub struct SupervisorBots {
    pub bus: BotBus,
    pub bindings: Arc<dyn BindingStore>,
    pub conversations: Arc<dyn ConversationStore>,
    /// BotThread 参与者目录；Gateway 必须使用同一实例，否则线程 ownership 会分叉。
    pub threads: SharedBotThreadStore,
    /// BotThread durable 日志；每 thread 单写入点。
    pub thread_log: SharedBotThreadLog,
    /// 链级计数账本；所有 bot actor 共享同一实例，否则 total 会按 actor 分叉。
    pub chain: Arc<ChainLedger>,
    pub memory: SharedMemoryStore,
    pub config: BotActorConfig,
    pub specs: Vec<BotSpec>,
}

impl Default for SupervisorBots {
    fn default() -> Self {
        Self {
            bus: BotBus::default(),
            bindings: Arc::new(MemoryBindingStore::new()),
            conversations: Arc::new(MemoryConversationStore::new()),
            threads: Arc::new(InMemoryBotThreadStore::new()),
            thread_log: Arc::new(MemoryBotThreadLog::new()),
            chain: Arc::new(ChainLedger::new()),
            memory: Arc::new(MemoryStoreMemory::new()),
            config: BotActorConfig::default(),
            specs: Vec::new(),
        }
    }
}

#[derive(Clone)]
struct SupervisorDeps {
    log: Arc<dyn SessionLog>,
    records: Arc<dyn SessionRecordStore>,
    bus: EventBus,
    clock: Arc<dyn Clock>,
    providers: Arc<dyn ProviderResolver>,
    tools: Arc<ToolRegistry>,
    config: SessionConfig,
    memory: SharedMemoryStore,
    projects: Option<Arc<dyn openbot_store::ProjectStore>>,
}

#[path = "supervisor_types.rs"]
mod types;

pub use types::{SessionInfo, SupervisorError};

/// 注册 AgentSpec；同版本同内容幂等。
#[derive(Clone, Debug)]
pub struct RegisterAgent {
    pub spec: AgentSpec,
}

/// RegisterAgent 的 Reply 包装。
#[derive(Clone, Debug, kameo::Reply)]
pub struct RegisterAgentReply {
    pub result: Result<AgentRef, SupervisorError>,
}

/// 读取已注册 AgentSpec；供 Bot 构造 SessionTemplate 派生 Agent。
#[derive(Clone, Debug)]
pub struct GetAgentSpec {
    pub agent: AgentRef,
}

/// GetAgentSpec 的 Reply 包装。
#[derive(Clone, Debug, kameo::Reply)]
pub struct GetAgentSpecReply {
    pub result: Result<AgentSpec, SupervisorError>,
}

/// 注册 BotSpec；同版本同内容幂等。
#[derive(Clone, Debug)]
pub struct RegisterBot {
    pub spec: BotSpec,
}

/// 取得/创建某 conversation 的 BotActor。
#[derive(Clone, Debug)]
pub struct EnsureBot {
    pub bot_id: BotId,
    pub conversation: ConversationId,
}

/// EnsureBot 的 Reply 包装：保留 BotNotRegistered 等错误供网关映射。
#[derive(Clone, Debug, kameo::Reply)]
pub struct EnsureBotReply {
    pub result: Result<ActorRef<BotActor>, SupervisorError>,
}

/// 取得/创建某 `(bot_id, thread_id)` 的 Profile Bot actor。
pub struct EnsureProfileBot {
    pub profile: Arc<BotProfile>,
    pub thread_id: ConversationId,
    pub registry: Option<SharedBotRegistry>,
    pub bus: ProfileBotBus,
}

/// EnsureProfileBot 的 Reply 包装。
#[derive(Clone, Debug, kameo::Reply)]
pub struct EnsureProfileBotReply {
    pub result: Result<ActorRef<ProfileBotActor>, SupervisorError>,
}

/// EnsureSession 的 Reply 包装：保留 Agent/Record 错误供网关映射。
#[derive(Clone, Debug, kameo::Reply)]
pub struct EnsureSessionReply {
    pub result: Result<SessionInfo, SupervisorError>,
}

/// 创建或返回现有 session；client_key 幂等。
#[derive(Clone, Debug)]
pub struct EnsureSession {
    pub spec: SessionSpec,
}

/// 查询 session 摘要。
#[derive(Clone, Debug)]
pub struct GetSession {
    pub session_id: SessionId,
}

/// 取 session 命令句柄；网关持有它发 Enqueue/Cancel/Approval。
#[derive(Clone, Debug)]
pub struct GetSessionHandle {
    pub session_id: SessionId,
}

/// 列出本进程已知 session。
#[derive(Clone, Copy, Debug)]
pub struct ListSessions;

/// 重命名 session；空字符串表示清除名称。
#[derive(Clone, Debug)]
pub struct RenameSession {
    pub session_id: SessionId,
    pub name: Option<String>,
}

/// RenameSession 的 Reply 包装：保留 SessionNotFound 供网关映射 404。
#[derive(Clone, Debug, kameo::Reply)]
pub struct RenameSessionReply {
    pub result: Result<SessionInfo, SupervisorError>,
}

/// 设置会话级模型；只影响之后启动的 turn。
#[derive(Clone, Debug)]
pub struct SetSessionModel {
    pub session_id: SessionId,
    pub model: ModelRef,
}

/// SetSessionModel 的 Reply 包装：保留 NotFound/Node 错误供网关映射。
#[derive(Clone, Debug, kameo::Reply)]
pub struct SetSessionModelReply {
    pub result: Result<ModelRef, SupervisorError>,
}

/// 项目删除后把 session 变回自由会话；返回受影响数量。
#[derive(Clone, Debug)]
pub struct DetachProject {
    pub project_id: ProjectId,
}

/// 归档 session；停止接收并 flush。
#[derive(Clone, Debug)]
pub struct ArchiveSession {
    pub session_id: SessionId,
}

/// 停止新输入、排空 active turn、flush；已有 session 不自动删除。
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct Drain {
    pub deadline_ms: u64,
}

/// drain 结果；timed_out 是到期仍未能 flush 的 session。
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, kameo::Reply)]
pub struct DrainAck {
    pub sessions: usize,
    pub timed_out: Vec<SessionId>,
}

/// 查询是否进入 drain；/readyz 用。
#[derive(Clone, Copy, Debug)]
pub struct IsDraining;

struct EnsureDone {
    key: String,
    client_key: Option<String>,
    result: Result<(SessionInfo, ActorRef<SessionActor>), SupervisorError>,
}

/// Supervisor actor。
pub struct SupervisorActor {
    deps: SupervisorDeps,
    agents: AgentCatalog,
    agent_actors: HashMap<AgentRef, ActorRef<AgentActor>>,
    sessions: HashMap<SessionId, ActorRef<SessionActor>>,
    infos: HashMap<SessionId, SessionInfo>,
    client_keys: HashMap<String, SessionId>,
    pending_ensures: HashMap<String, Vec<ReplySender<EnsureSessionReply>>>,
    pending_remote: HashMap<String, Vec<ReplySender<EnsureSessionReply>>>,
    /// 显式注册的远端 placement 节点。
    nodes: HashMap<NodeId, Arc<dyn NodePeer>>,
    /// 远端事件镜像任务；归档时取消。
    remote_mirrors: HashMap<SessionId, tokio_util::sync::CancellationToken>,
    draining: bool,
    bot_specs: HashMap<BotId, Arc<BotSpec>>,
    bots: HashMap<ConversationId, ActorRef<BotActor>>,
    profile_bots: HashMap<(BotId, ConversationId), ActorRef<ProfileBotActor>>,
    bot_deps: SupervisorBots,
}

impl Actor for SupervisorActor {
    type Args = SupervisorInit;
    type Error = std::convert::Infallible;

    async fn on_start(init: Self::Args, actor_ref: ActorRef<Self>) -> Result<Self, Self::Error> {
        let mut bot_deps = init.bots;
        let initial_bots = std::mem::take(&mut bot_deps.specs);
        let deps = SupervisorDeps {
            log: init.log,
            records: init.records,
            bus: init.bus,
            clock: init.clock,
            providers: init.providers,
            tools: init.tools,
            config: init.config,
            memory: bot_deps.memory.clone(),
            projects: init.projects,
        };
        let mut agents = AgentCatalog::new();
        for spec in init.initial_agents {
            if let Err(error) = agents.register(spec) {
                tracing::error!(%error, "failed to register initial agent");
            }
        }
        let mut supervisor = Self {
            deps,
            agents,
            agent_actors: HashMap::new(),
            sessions: HashMap::new(),
            infos: HashMap::new(),
            client_keys: HashMap::new(),
            pending_ensures: HashMap::new(),
            pending_remote: HashMap::new(),
            nodes: HashMap::new(),
            remote_mirrors: HashMap::new(),
            draining: false,
            bot_specs: HashMap::new(),
            bots: HashMap::new(),
            profile_bots: HashMap::new(),
            bot_deps,
        };
        for spec in initial_bots {
            if let Err(error) = supervisor.register_bot_spec(spec) {
                tracing::error!(%error, "failed to register initial bot");
            }
        }

        for record in init.initial_records {
            if record.status == SessionStatus::Archived {
                continue;
            }
            let Ok(agent) = supervisor.agents.resolve(
                &record.spec.agent,
                supervisor.deps.providers.as_ref(),
                supervisor.deps.tools.clone(),
                supervisor.deps.clock.now_ms(),
            ) else {
                tracing::error!(session = %record.id, "cannot restore session: agent unavailable");
                continue;
            };
            let key = format!("__restore_{}", record.id);
            supervisor.pending_ensures.insert(key.clone(), Vec::new());
            spawn_ensure(
                actor_ref.clone(),
                supervisor.deps.clone(),
                key,
                record.id,
                record.spec,
                agent,
            );
        }
        Ok(supervisor)
    }
}

impl Message<RegisterAgent> for SupervisorActor {
    type Reply = RegisterAgentReply;

    async fn handle(
        &mut self,
        msg: RegisterAgent,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        RegisterAgentReply {
            result: self
                .agents
                .register(msg.spec)
                .map_err(SupervisorError::Agent),
        }
    }
}

impl Message<GetAgentSpec> for SupervisorActor {
    type Reply = GetAgentSpecReply;

    async fn handle(
        &mut self,
        msg: GetAgentSpec,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        GetAgentSpecReply {
            result: self
                .agents
                .get(&msg.agent)
                .map(|spec| (*spec).clone())
                .ok_or_else(|| {
                    SupervisorError::Internal(format!("agent {} is not registered", msg.agent))
                }),
        }
    }
}

impl Message<RegisterBot> for SupervisorActor {
    type Reply = Result<BotId, SupervisorError>;

    async fn handle(
        &mut self,
        msg: RegisterBot,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.register_bot_spec(msg.spec)
    }
}

impl Message<EnsureBot> for SupervisorActor {
    type Reply = EnsureBotReply;

    async fn handle(
        &mut self,
        msg: EnsureBot,
        ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        if self.draining {
            return EnsureBotReply {
                result: Err(SupervisorError::Draining),
            };
        }
        if let Some(actor) = self.bots.get(&msg.conversation) {
            return EnsureBotReply {
                result: Ok(actor.clone()),
            };
        }
        let Some(spec) = self.bot_specs.get(&msg.bot_id).cloned() else {
            return EnsureBotReply {
                result: Err(SupervisorError::BotNotRegistered(msg.bot_id.clone())),
            };
        };
        let provider = match self.deps.providers.resolve(&spec.model) {
            Ok(provider) => provider,
            Err(error) => {
                return EnsureBotReply {
                    result: Err(SupervisorError::Agent(error)),
                };
            }
        };
        let services: Arc<dyn BotServices> = Arc::new(SupervisorBotServices {
            supervisor: ctx.actor_ref().clone(),
        });
        let actor = BotActor::spawn(BotInit {
            spec,
            provider,
            conversation: msg.conversation.clone(),
            services,
            bindings: self.bot_deps.bindings.clone(),
            conversations: self.bot_deps.conversations.clone(),
            memory: self.bot_deps.memory.clone(),
            bus: self.bot_deps.bus.clone(),
            clock: self.deps.clock.clone(),
            config: self.bot_deps.config,
        });
        self.bots.insert(msg.conversation, actor.clone());
        EnsureBotReply { result: Ok(actor) }
    }
}

impl Message<EnsureProfileBot> for SupervisorActor {
    type Reply = EnsureProfileBotReply;

    async fn handle(
        &mut self,
        msg: EnsureProfileBot,
        ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        if self.draining {
            return EnsureProfileBotReply {
                result: Err(SupervisorError::Draining),
            };
        }
        let key = (msg.profile.id.clone(), msg.thread_id.clone());
        if let Some(actor) = self.profile_bots.get(&key) {
            return EnsureProfileBotReply {
                result: Ok(actor.clone()),
            };
        }
        let Some(agent_spec) = self.agents.get(&msg.profile.agent) else {
            return EnsureProfileBotReply {
                result: Err(SupervisorError::Internal(format!(
                    "bot {} references unregistered agent {}",
                    msg.profile.id, msg.profile.agent
                ))),
            };
        };
        let provider = match self.deps.providers.resolve(&agent_spec.model) {
            Ok(provider) => provider,
            Err(error) => {
                return EnsureProfileBotReply {
                    result: Err(SupervisorError::Agent(error)),
                };
            }
        };
        let services: Arc<dyn BotServices> = Arc::new(SupervisorBotServices {
            supervisor: ctx.actor_ref().clone(),
        });
        let messenger: Arc<dyn BotMessenger> = Arc::new(SupervisorBotMessenger {
            supervisor: ctx.actor_ref().clone(),
            registry: msg.registry.clone(),
            threads: self.bot_deps.threads.clone(),
            thread_log: self.bot_deps.thread_log.clone(),
            clock: self.deps.clock.clone(),
            bus: msg.bus.clone(),
        });
        let actor = ProfileBotActor::spawn(ProfileBotInit {
            profile: msg.profile,
            thread_id: msg.thread_id.clone(),
            provider,
            conversations: self.bot_deps.conversations.clone(),
            memory: self.bot_deps.memory.clone(),
            chain: self.bot_deps.chain.clone(),
            thread_log: self.bot_deps.thread_log.clone(),
            registry: msg.registry,
            services,
            messenger,
            bus: msg.bus,
            clock: self.deps.clock.clone(),
            config: ProfileBotActorConfig::default(),
        });
        self.profile_bots.insert(key, actor.clone());
        EnsureProfileBotReply { result: Ok(actor) }
    }
}

impl Message<EnsureSession> for SupervisorActor {
    type Reply = DelegatedReply<EnsureSessionReply>;

    async fn handle(
        &mut self,
        msg: EnsureSession,
        ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        if self.draining {
            return ctx.reply(EnsureSessionReply {
                result: Err(SupervisorError::Draining),
            });
        }

        // 新会话显式固化当时的默认模型；存量会话不再受后续默认切换影响。
        let mut spec = msg.spec;
        if spec.model.is_none() {
            spec.model = self.deps.providers.default_model();
        }

        if let Some(client_key) = &spec.client_key
            && let Some(session_id) = self.client_keys.get(client_key).cloned()
        {
            return match self.infos.get(&session_id).cloned() {
                Some(info) => ctx.reply(EnsureSessionReply { result: Ok(info) }),
                None => ctx.reply(EnsureSessionReply {
                    result: Err(SupervisorError::Internal(
                        "client key points to a missing session".to_owned(),
                    )),
                }),
            };
        }

        let agent = match self.agents.resolve(
            &spec.agent,
            self.deps.providers.as_ref(),
            self.deps.tools.clone(),
            self.deps.clock.now_ms(),
        ) {
            Ok(agent) => agent,
            Err(error) => {
                return ctx.reply(EnsureSessionReply {
                    result: Err(error.into()),
                });
            }
        };
        self.agent_actors
            .entry(spec.agent.clone())
            .or_insert_with(|| spawn_agent_actor(agent.clone()));

        let key = spec
            .client_key
            .clone()
            .unwrap_or_else(|| format!("__anon_{}", SessionId::generate()));
        if self.pending_ensures.contains_key(&key) {
            let (delegated, sender) = ctx.reply_sender();
            if let Some(sender) = sender {
                self.pending_ensures
                    .get_mut(&key)
                    .expect("pending key exists")
                    .push(sender);
            }
            return delegated;
        }

        self.pending_ensures.insert(key.clone(), Vec::new());
        let (delegated, sender) = ctx.reply_sender();
        if let Some(sender) = sender {
            self.pending_ensures
                .get_mut(&key)
                .expect("pending key exists")
                .push(sender);
        }
        spawn_ensure(
            ctx.actor_ref().clone(),
            self.deps.clone(),
            key,
            SessionId::generate(),
            spec,
            agent,
        );
        delegated
    }
}

impl Message<EnsureDone> for SupervisorActor {
    type Reply = ();

    async fn handle(
        &mut self,
        msg: EnsureDone,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        let waiters = self.pending_ensures.remove(&msg.key).unwrap_or_default();
        match msg.result {
            Ok((info, actor)) => {
                self.sessions.insert(info.session_id.clone(), actor);
                if let Some(client_key) = msg.client_key {
                    self.client_keys.insert(client_key, info.session_id.clone());
                }
                self.infos.insert(info.session_id.clone(), info.clone());
                for waiter in waiters {
                    waiter.send(EnsureSessionReply {
                        result: Ok(info.clone()),
                    });
                }
            }
            Err(error) => {
                for waiter in waiters {
                    waiter.send(EnsureSessionReply {
                        result: Err(error.clone()),
                    });
                }
            }
        }
    }
}

impl Message<GetSession> for SupervisorActor {
    type Reply = Option<SessionInfo>;

    async fn handle(
        &mut self,
        msg: GetSession,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.infos.get(&msg.session_id).cloned()
    }
}

impl Message<GetSessionHandle> for SupervisorActor {
    type Reply = Option<SessionHandle>;

    async fn handle(
        &mut self,
        msg: GetSessionHandle,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        if let Some(info) = self.infos.get(&msg.session_id)
            && let Some(node) = &info.node
        {
            return self.nodes.get(node).map(|peer| {
                SessionHandle::Remote(RemoteSessionClient::new(
                    node.clone(),
                    msg.session_id.clone(),
                    peer.clone(),
                ))
            });
        }
        self.sessions
            .get(&msg.session_id)
            .cloned()
            .map(SessionHandle::Local)
    }
}

impl Message<ListSessions> for SupervisorActor {
    type Reply = Vec<SessionInfo>;

    async fn handle(
        &mut self,
        _msg: ListSessions,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        let mut infos = self.infos.values().cloned().collect::<Vec<_>>();
        infos.sort_by(|a, b| {
            a.created_at_ms
                .cmp(&b.created_at_ms)
                .then_with(|| a.session_id.cmp(&b.session_id))
        });
        infos
    }
}

impl Message<SetSessionModel> for SupervisorActor {
    type Reply = SetSessionModelReply;

    async fn handle(
        &mut self,
        msg: SetSessionModel,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        if self
            .infos
            .get(&msg.session_id)
            .is_some_and(|info| info.node.is_some())
        {
            return SetSessionModelReply {
                result: Err(SupervisorError::Node(
                    "remote sessions do not support model switching yet".to_owned(),
                )),
            };
        }
        let Some(actor) = self.sessions.get(&msg.session_id).cloned() else {
            return SetSessionModelReply {
                result: Err(SupervisorError::SessionNotFound(msg.session_id)),
            };
        };
        let reply = match actor
            .ask(crate::session::SetSessionModel {
                model: msg.model.clone(),
            })
            .await
        {
            Ok(reply) => reply,
            Err(error) => {
                return SetSessionModelReply {
                    result: Err(SupervisorError::Internal(format!(
                        "session actor unavailable: {error}"
                    ))),
                };
            }
        };
        match reply.result {
            Ok(model) => {
                if let Some(info) = self.infos.get_mut(&msg.session_id) {
                    info.model = Some(model.clone());
                }
                SetSessionModelReply { result: Ok(model) }
            }
            Err(error) => SetSessionModelReply {
                result: Err(SupervisorError::Internal(error.to_string())),
            },
        }
    }
}

impl Message<ArchiveSession> for SupervisorActor {
    type Reply = ();

    async fn handle(
        &mut self,
        msg: ArchiveSession,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        if self.archive_remote_session(&msg.session_id) {
            return;
        }
        let Some(actor) = self.sessions.remove(&msg.session_id) else {
            return;
        };
        if let Some(info) = self.infos.get_mut(&msg.session_id) {
            info.status = SessionStatus::Archived;
        }
        self.client_keys
            .retain(|_, session_id| session_id != &msg.session_id);
        let records = self.deps.records.clone();
        let session_id = msg.session_id;
        tokio::spawn(async move {
            let _ = actor.ask(ArchiveRequest).await;
            let _ = records
                .update_status(&session_id, SessionStatus::Archived)
                .await;
        });
    }
}

impl Message<Drain> for SupervisorActor {
    type Reply = DelegatedReply<DrainAck>;

    async fn handle(&mut self, msg: Drain, ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        self.draining = true;
        let sessions = self
            .sessions
            .iter()
            .map(|(id, actor)| (id.clone(), actor.clone()))
            .collect::<Vec<_>>();
        let profile_bots = self.profile_bots.values().cloned().collect::<Vec<_>>();
        let (delegated, sender) = ctx.reply_sender();
        let clock = self.deps.clock.clone();
        tokio::spawn(async move {
            for actor in &profile_bots {
                let _ = actor.tell(ProfileBotStop::default()).await;
            }
            let deadline = clock.now_ms().saturating_add(msg.deadline_ms);
            for (_, actor) in &sessions {
                let _ = actor
                    .tell(DrainRequest {
                        deadline_ms: msg.deadline_ms,
                    })
                    .await;
            }
            let mut cancelled = false;
            let mut timed_out = Vec::new();
            loop {
                let mut pending = Vec::new();
                for (id, actor) in &sessions {
                    let snapshot = tokio::time::timeout(
                        std::time::Duration::from_millis(500),
                        actor.ask(QueryRequest),
                    )
                    .await;
                    match snapshot {
                        Ok(Ok(snapshot)) if snapshot.drained => {}
                        _ => pending.push(id.clone()),
                    }
                }
                if pending.is_empty() {
                    break;
                }
                let now = clock.now_ms();
                if now >= deadline {
                    if !cancelled {
                        cancelled = true;
                        for (id, actor) in &sessions {
                            if pending.contains(id) {
                                let _ = actor
                                    .tell(CancelRequest {
                                        turn_id: None,
                                        reason: Some(CancelReason::Shutdown),
                                    })
                                    .await;
                            }
                        }
                    } else if now >= deadline.saturating_add(2_000) {
                        timed_out = pending;
                        break;
                    }
                }
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
            if let Some(sender) = sender {
                sender.send(DrainAck {
                    sessions: sessions.len(),
                    timed_out,
                });
            }
        });
        delegated
    }
}

impl Message<IsDraining> for SupervisorActor {
    type Reply = bool;

    async fn handle(
        &mut self,
        _msg: IsDraining,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.draining
    }
}

impl SupervisorActor {
    fn register_bot_spec(&mut self, spec: BotSpec) -> Result<BotId, SupervisorError> {
        spec.validate().map_err(SupervisorError::Bot)?;
        if let Some(existing) = self.bot_specs.get(&spec.id)
            && existing.version == spec.version
            && existing.as_ref() != &spec
        {
            return Err(SupervisorError::Bot(BotSpecError::new(format!(
                "bot {} version {} already exists with different content",
                spec.id, spec.version
            ))));
        }
        let id = spec.id.clone();
        self.bot_specs.insert(id.clone(), Arc::new(spec));
        Ok(id)
    }
}

/// 用 Supervisor 把 Bot-to-bot 消息投递给目标 Bot 的新 turn。
struct SupervisorBotMessenger {
    supervisor: ActorRef<SupervisorActor>,
    registry: Option<SharedBotRegistry>,
    threads: SharedBotThreadStore,
    thread_log: SharedBotThreadLog,
    clock: Arc<dyn Clock>,
    bus: ProfileBotBus,
}

#[async_trait]
impl BotMessenger for SupervisorBotMessenger {
    async fn send_message(
        &self,
        sender: Arc<BotProfile>,
        target: Arc<BotProfile>,
        thread_id: ConversationId,
        text: String,
        envelope: ChainEnvelope,
    ) -> Result<crate::bot::profile::tools::BotMessageReceipt, String> {
        let thread_id = self
            .bot_dm_thread(&sender, &target, thread_id)
            .await
            .map_err(|error| error.to_string())?;
        let reply = self
            .supervisor
            .ask(EnsureProfileBot {
                profile: target,
                thread_id: thread_id.clone(),
                registry: self.registry.clone(),
                bus: self.bus.clone(),
            })
            .await
            .map_err(|error| format!("supervisor unavailable: {error}"))?;
        let actor = reply.result.map_err(|error| error.to_string())?;
        let reply = actor
            .ask(ProfileBotIngest::text(text).with_envelope(envelope))
            .await
            .map_err(|error| format!("bot actor unavailable: {error}"))?;
        let turn_id = reply
            .result
            .map(|accepted| accepted.turn_id)
            .map_err(|error| error.to_string())?;
        Ok(crate::bot::profile::tools::BotMessageReceipt { thread_id, turn_id })
    }

    async fn notify_parent_stopped(
        &self,
        bot_id: BotId,
        thread_id: ConversationId,
        turn_id: BotTurnId,
        parent_turn_id: BotTurnId,
    ) -> Result<(), String> {
        let Some(registry) = &self.registry else {
            return Ok(());
        };
        let Some(record) = registry
            .get(&bot_id)
            .await
            .map_err(|error| format!("bot lookup failed: {error}"))?
        else {
            return Ok(());
        };
        let reply = self
            .supervisor
            .ask(EnsureProfileBot {
                profile: Arc::new(record.profile),
                thread_id,
                registry: self.registry.clone(),
                bus: self.bus.clone(),
            })
            .await
            .map_err(|error| format!("supervisor unavailable: {error}"))?;
        let actor = reply.result.map_err(|error| error.to_string())?;
        actor
            .tell(ParentStopped {
                turn_id,
                parent_turn_id,
            })
            .await
            .map_err(|error| format!("bot actor unavailable: {error}"))
    }
}

impl SupervisorBotMessenger {
    /// Bot 只能写自己参与的线程；目标不是当前线程参与者时，改投这一对 Bot 的 DM 线程。
    /// 这是参与者边界的一部分：用户↔Bot 线程不能因为一次 bot-to-bot 消息变成三方线程。
    async fn bot_dm_thread(
        &self,
        sender: &BotProfile,
        target: &BotProfile,
        current: ConversationId,
    ) -> Result<ConversationId, openbot_store::BotThreadError> {
        if let Some(thread) = self.threads.get(&current).await?
            && thread.has_bot(&sender.id)
            && thread.has_bot(&target.id)
        {
            if thread.status == BotThreadStatus::Closed {
                return Err(openbot_store::BotThreadError::Closed(
                    current.as_str().to_owned(),
                ));
            }
            return Ok(current);
        }
        let thread_id = dm_thread_id(&sender.id, &target.id);
        let now_ms = self.clock.now_ms();
        let thread = BotThread::bot_dm(
            thread_id.clone(),
            sender.id.clone(),
            target.id.clone(),
            sender.scope.clone(),
            now_ms,
        );
        let ensured = self.threads.ensure(&thread).await?;
        if ensured.created {
            let _ = self
                .thread_log
                .append(
                    &thread.id,
                    now_ms,
                    None,
                    None,
                    openbot_core::BotThreadEventKind::ThreadStarted {
                        participants: thread.participants.clone(),
                        scope: thread.scope.clone(),
                    },
                )
                .await;
        }
        Ok(thread_id)
    }
}

/// 同一对 Bot 的 DM 线程 id 必须稳定，回复才能落回同一 thread。
fn dm_thread_id(first: &BotId, second: &BotId) -> ConversationId {
    let (left, right) = if first.as_str() <= second.as_str() {
        (first, second)
    } else {
        (second, first)
    };
    ConversationId::from_string(format!("conv_dm_{}__{}", left.as_str(), right.as_str()))
}

/// 用 Supervisor 实现 BotServices；Bot task 通过它读目录/建 session/派发。
pub struct SupervisorBotServices {
    supervisor: ActorRef<SupervisorActor>,
}

#[async_trait]
impl BotServices for SupervisorBotServices {
    async fn list_sessions(&self) -> Result<Vec<BotSession>, BotServiceError> {
        let sessions = self
            .supervisor
            .ask(ListSessions)
            .await
            .map_err(|error| BotServiceError::Unavailable(error.to_string()))?;
        Ok(sessions.into_iter().map(session_to_bot).collect())
    }

    async fn ensure_session(&self, spec: SessionSpec) -> Result<BotSession, BotServiceError> {
        let reply = self
            .supervisor
            .ask(EnsureSession { spec })
            .await
            .map_err(|error| BotServiceError::Unavailable(error.to_string()))?;
        reply
            .result
            .map(session_to_bot)
            .map_err(|error| BotServiceError::Rejected(error.to_string()))
    }

    async fn dispatch(
        &self,
        session_id: &SessionId,
        turn: crate::session::EnqueueTurn,
    ) -> Result<crate::session::Accepted, BotServiceError> {
        let actor = self
            .supervisor
            .ask(GetSessionHandle {
                session_id: session_id.clone(),
            })
            .await
            .map_err(|error| BotServiceError::Unavailable(error.to_string()))?
            .ok_or_else(|| BotServiceError::NotFound(session_id.to_string()))?;
        actor.enqueue(turn).await.map_err(|error| match error {
            crate::session::SessionHandleError::EnqueueRejected(message) => {
                BotServiceError::Rejected(message.to_string())
            }
            other => BotServiceError::Unavailable(other.to_string()),
        })
    }

    async fn dispatch_owned(
        &self,
        bot_id: &BotId,
        session_id: &SessionId,
        turn: crate::session::EnqueueTurn,
    ) -> Result<crate::session::Accepted, BotServiceError> {
        // owner 检查必须和 enqueue 在同一个服务边界完成；工具层先查一次只是给模型
        // 更早的错误信息，不能作为唯一防线。
        let info = self
            .supervisor
            .ask(GetSession {
                session_id: session_id.clone(),
            })
            .await
            .map_err(|error| BotServiceError::Unavailable(error.to_string()))?
            .ok_or_else(|| BotServiceError::NotFound(session_id.to_string()))?;
        if !matches!(
            &info.owner,
            SessionOwner::Bot { bot_id: owner } if owner == bot_id
        ) {
            return Err(BotServiceError::Rejected(format!(
                "session {session_id} is not owned by bot {bot_id}"
            )));
        }
        self.dispatch(session_id, turn).await
    }

    async fn cancel(
        &self,
        session_id: &SessionId,
        reason: CancelReason,
    ) -> Result<(), BotServiceError> {
        let handle = self
            .supervisor
            .ask(GetSessionHandle {
                session_id: session_id.clone(),
            })
            .await
            .map_err(|error| BotServiceError::Unavailable(error.to_string()))?
            .ok_or_else(|| BotServiceError::NotFound(session_id.to_string()))?;
        handle
            .cancel(None, Some(reason))
            .await
            .map(|_| ())
            .map_err(|error| BotServiceError::Unavailable(error.to_string()))
    }

    async fn list_owned_sessions(
        &self,
        bot_id: &BotId,
    ) -> Result<Vec<BotSession>, BotServiceError> {
        let sessions = self
            .supervisor
            .ask(ListSessions)
            .await
            .map_err(|error| BotServiceError::Unavailable(error.to_string()))?;
        Ok(sessions
            .into_iter()
            .filter(|info| {
                matches!(
                    &info.owner,
                    SessionOwner::Bot { bot_id: owner } if owner == bot_id
                )
            })
            .map(session_to_bot)
            .collect())
    }

    async fn query_session(
        &self,
        session_id: &SessionId,
    ) -> Result<crate::session::SessionSnapshot, BotServiceError> {
        let handle = self
            .supervisor
            .ask(GetSessionHandle {
                session_id: session_id.clone(),
            })
            .await
            .map_err(|error| BotServiceError::Unavailable(error.to_string()))?
            .ok_or_else(|| BotServiceError::NotFound(session_id.to_string()))?;
        handle
            .query()
            .await
            .map_err(|error| BotServiceError::Unavailable(error.to_string()))
    }

    async fn resolve_approval(
        &self,
        session_id: &SessionId,
        approval_id: ApprovalId,
        decision: ApprovalDecision,
        reason: Option<String>,
    ) -> Result<bool, BotServiceError> {
        let handle = self
            .supervisor
            .ask(GetSessionHandle {
                session_id: session_id.clone(),
            })
            .await
            .map_err(|error| BotServiceError::Unavailable(error.to_string()))?
            .ok_or_else(|| BotServiceError::NotFound(session_id.to_string()))?;
        handle
            .resolve_approval(approval_id, decision, reason)
            .await
            .map(|ack| ack.resolved)
            .map_err(|error| BotServiceError::Unavailable(error.to_string()))
    }

    async fn resolve_agent_spec(&self, agent: &AgentRef) -> Result<AgentSpec, BotServiceError> {
        let reply = self
            .supervisor
            .ask(GetAgentSpec {
                agent: agent.clone(),
            })
            .await
            .map_err(|error| BotServiceError::Unavailable(error.to_string()))?;
        reply
            .result
            .map_err(|error| BotServiceError::NotFound(error.to_string()))
    }

    async fn register_agent(&self, spec: AgentSpec) -> Result<AgentRef, BotServiceError> {
        let reply = self
            .supervisor
            .ask(RegisterAgent { spec })
            .await
            .map_err(|error| BotServiceError::Unavailable(error.to_string()))?;
        reply
            .result
            .map_err(|error| BotServiceError::Rejected(error.to_string()))
    }
}

fn session_to_bot(info: SessionInfo) -> BotSession {
    BotSession {
        session_id: info.session_id,
        agent: info.agent,
        status: info.status,
        cwd: info.cwd,
        created_at_ms: info.created_at_ms,
        owner: info.owner,
    }
}

#[path = "supervisor_catalog.rs"]
mod catalog;

#[path = "supervisor_create.rs"]
mod create;

use create::spawn_ensure;

#[path = "supervisor_placement.rs"]
mod placement;

pub use placement::{EnsureSessionOnNode, RegisterNode};

#[cfg(test)]
#[path = "supervisor_test.rs"]
mod tests;

#[cfg(test)]
#[path = "supervisor_remote_test.rs"]
mod remote_tests;

#[cfg(test)]
#[path = "supervisor_recovery_test.rs"]
mod recovery_tests;
