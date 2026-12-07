//! Supervisor：目录、生命周期、session 创建/恢复。
//! 负责 Agent 注册、EnsureSession 幂等、懒启动 AgentActor、resume 目录。
//! 不处理 token、工具或会话内 turn 状态；这些在 SessionActor。

use std::collections::HashMap;
use std::sync::Arc;

use kameo::actor::{Actor, ActorRef, Spawn};
use kameo::message::{Context, Message};
use kameo::reply::{DelegatedReply, ReplySender};
use openbot_core::{
    AgentRef, AgentSpec, Clock, SessionId, SessionRecord, SessionSpec, SessionStatus,
};
use openbot_store::{LogError, RecordError, SessionLog, SessionRecordStore};
use openbot_tools::ToolRegistry;

use crate::agent::{
    AgentActor, AgentCatalog, AgentError, ProviderResolver, ResolvedAgent, spawn_agent_actor,
};
use crate::bus::EventBus;
use crate::session::{
    ArchiveRequest, RecoveredSession, SessionActor, SessionConfig, SessionInit, recover,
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
}

/// 对外 session 摘要。
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SessionInfo {
    pub session_id: SessionId,
    pub agent: AgentRef,
    pub status: SessionStatus,
    pub cwd: std::path::PathBuf,
    pub created_at_ms: u64,
}

/// Supervisor 错误；网关映射 404/409/500。
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SupervisorError {
    #[error(transparent)]
    Agent(#[from] AgentError),
    #[error("session record error: {0}")]
    Record(String),
    #[error("session log error: {0}")]
    Log(String),
    #[error("supervisor is draining")]
    Draining,
    #[error("session {0} not found")]
    SessionNotFound(SessionId),
    #[error("internal supervisor error: {0}")]
    Internal(String),
}

impl From<RecordError> for SupervisorError {
    fn from(error: RecordError) -> Self {
        Self::Record(error.to_string())
    }
}

impl From<LogError> for SupervisorError {
    fn from(error: LogError) -> Self {
        Self::Log(error.to_string())
    }
}

/// 注册 AgentSpec；同版本同内容幂等。
#[derive(Clone, Debug)]
pub struct RegisterAgent {
    pub spec: AgentSpec,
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

/// 归档 session；停止接收并 flush。
#[derive(Clone, Debug)]
pub struct ArchiveSession {
    pub session_id: SessionId,
}

/// 停止创建新 session；已有 session 继续。
#[derive(Clone, Copy, Debug)]
pub struct Drain;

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
    draining: bool,
}

impl Actor for SupervisorActor {
    type Args = SupervisorInit;
    type Error = std::convert::Infallible;

    async fn on_start(init: Self::Args, actor_ref: ActorRef<Self>) -> Result<Self, Self::Error> {
        let deps = SupervisorDeps {
            log: init.log,
            records: init.records,
            bus: init.bus,
            clock: init.clock,
            providers: init.providers,
            tools: init.tools,
            config: init.config,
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
            draining: false,
        };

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
    type Reply = Result<AgentRef, SupervisorError>;

    async fn handle(
        &mut self,
        msg: RegisterAgent,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.agents
            .register(msg.spec)
            .map_err(SupervisorError::Agent)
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

        if let Some(client_key) = &msg.spec.client_key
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
            &msg.spec.agent,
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
            .entry(msg.spec.agent.clone())
            .or_insert_with(|| spawn_agent_actor(agent.clone()));

        let key = msg
            .spec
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
            msg.spec.clone(),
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
    type Reply = Option<ActorRef<SessionActor>>;

    async fn handle(
        &mut self,
        msg: GetSessionHandle,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.sessions.get(&msg.session_id).cloned()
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

impl Message<ArchiveSession> for SupervisorActor {
    type Reply = ();

    async fn handle(
        &mut self,
        msg: ArchiveSession,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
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
    type Reply = ();

    async fn handle(&mut self, _msg: Drain, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        self.draining = true;
    }
}

fn spawn_ensure(
    supervisor: ActorRef<SupervisorActor>,
    deps: SupervisorDeps,
    key: String,
    session_id: SessionId,
    spec: SessionSpec,
    agent: Arc<ResolvedAgent>,
) {
    let client_key = spec.client_key.clone();
    tokio::spawn(async move {
        let result = create_session(&deps, &session_id, &spec, agent).await;
        let _ = supervisor
            .tell(EnsureDone {
                key,
                client_key,
                result,
            })
            .await;
    });
}

async fn create_session(
    deps: &SupervisorDeps,
    session_id: &SessionId,
    spec: &SessionSpec,
    agent: Arc<ResolvedAgent>,
) -> Result<(SessionInfo, ActorRef<SessionActor>), SupervisorError> {
    let recovered = recover(deps.log.as_ref(), session_id).await?;
    let status = recovered.state.status;
    let info = SessionInfo {
        session_id: session_id.clone(),
        agent: spec.agent.clone(),
        status,
        cwd: spec.cwd.clone(),
        created_at_ms: deps.clock.now_ms(),
    };
    let record = SessionRecord {
        id: session_id.clone(),
        spec: spec.clone(),
        status,
        created_at_ms: info.created_at_ms,
    };
    deps.records.put(&record).await?;
    let actor = SessionActor::spawn(SessionInit {
        id: session_id.clone(),
        spec: spec.clone(),
        agent,
        log: deps.log.clone(),
        bus: deps.bus.clone(),
        clock: deps.clock.clone(),
        recovery: RecoveredSession {
            state: recovered.state,
            interrupted: recovered.interrupted,
        },
        config: deps.config.clone(),
    });
    Ok((info, actor))
}

#[cfg(test)]
#[path = "supervisor_test.rs"]
mod tests;
