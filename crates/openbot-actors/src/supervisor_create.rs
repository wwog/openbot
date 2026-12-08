//! Session 创建/恢复：分配 SessionInfo、写目录记录、spawn SessionActor。
//! 在 tokio task 中运行，避免 supervisor actor handler await IO。
//! 不处理 EnsureSession 幂等（supervisor.rs 的 pending/client_keys 负责）。

use super::*;

pub(super) fn spawn_ensure(
    supervisor: ActorRef<SupervisorActor>,
    deps: SupervisorDeps,
    key: String,
    session_id: SessionId,
    spec: SessionSpec,
    agent: Arc<ResolvedAgent>,
) {
    let client_key = spec.client_key.clone();
    tokio::spawn(async move {
        let result = create_session(&supervisor, &deps, &session_id, &spec, agent).await;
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
    supervisor: &ActorRef<SupervisorActor>,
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
        model: spec.model.clone(),
        cwd: spec.cwd.clone(),
        created_at_ms: deps.clock.now_ms(),
        name: spec.name.clone(),
        project_id: spec.project_id.clone(),
        owner: spec.owner.clone(),
        node: None,
    };
    let record = SessionRecord {
        id: session_id.clone(),
        spec: spec.clone(),
        status,
        created_at_ms: info.created_at_ms,
    };
    deps.records.put(&record).await?;
    let depth = spec
        .metadata
        .get(crate::subagent::SPAWN_DEPTH_KEY)
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    let host = Arc::new(crate::subagent::ActorToolHost::new(
        supervisor.clone(),
        session_id.clone(),
        spec.agent.clone(),
        spec.cwd.clone(),
        depth,
        agent.spec.limits.max_spawn_depth,
        deps.log.clone(),
    ));
    let actor = SessionActor::spawn(SessionInit {
        id: session_id.clone(),
        spec: spec.clone(),
        agent,
        log: deps.log.clone(),
        bus: deps.bus.clone(),
        clock: deps.clock.clone(),
        providers: deps.providers.clone(),
        recovery: RecoveredSession {
            state: recovered.state,
            interrupted: recovered.interrupted,
        },
        config: deps.config.clone(),
        host: Some(host),
        depth,
        memory: Some(crate::session::SessionMemory::new(
            deps.memory.clone(),
            spec.owner.clone(),
            spec.project_id.clone(),
            deps.projects.clone(),
            8,
        )),
    });
    Ok((info, actor))
}
