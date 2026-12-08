//! SessionActor：会话唯一逻辑写入点。
//! 负责队列、turn 生命周期、审批 resolver、取消围栏、恢复补事件。
//! 不 await 模型/工具/磁盘；长任务交给 TurnWorker，落盘交给 SessionWriter。

use std::collections::HashMap;
use std::sync::Arc;

use kameo::actor::{Actor, ActorRef, WeakActorRef};
use kameo::error::ActorStopReason;
use kameo::message::{Context, Message};
use openbot_core::{
    ApprovalId, CancelReason, Clock, EventPayload, SessionId, SessionSpec, SessionStatus, TraceId,
    Turn, TurnBudget, TurnId, TurnKind, TurnOutcome,
};
use openbot_store::SessionLog;
use tokio::sync::mpsc::unbounded_channel;

use crate::agent::{ProviderResolver, ResolvedAgent};
use crate::bus::EventBus;

use super::approvals::{ApprovalInfo, ApprovalRegistry};
use super::memory::SessionMemory;
use super::messages::ApprovalRequest;
use super::recovery::RecoveredSession;
use super::state::SessionState;
use super::worker::{WorkerConfig, WorkerReport};
use super::writer::{WriterHandle, WriterNotice, spawn_writer};

/// Session 运行配置；由 Supervisor 注入。
#[derive(Clone, Debug)]
pub struct SessionConfig {
    pub max_queue_depth: usize,
    pub approval_timeout_ms: u64,
    pub worker: WorkerConfig,
}

impl Default for SessionConfig {
    fn default() -> Self {
        Self {
            max_queue_depth: 32,
            approval_timeout_ms: 5 * 60 * 1000,
            worker: WorkerConfig::default(),
        }
    }
}

/// actor 启动参数；恢复状态已由 Supervisor 读盘。
pub struct SessionInit {
    pub id: SessionId,
    pub spec: SessionSpec,
    pub agent: Arc<ResolvedAgent>,
    pub log: Arc<dyn SessionLog>,
    pub bus: EventBus,
    pub clock: Arc<dyn Clock>,
    /// 每次 turn 启动时重新解析模型；活动 turn 不受后续设置变更影响。
    pub providers: Arc<dyn ProviderResolver>,
    pub recovery: RecoveredSession,
    pub config: SessionConfig,
    /// 子代理/用户输入宿主；直接嵌入测试可为 None。
    pub host: Option<Arc<dyn openbot_tools::ToolHost>>,
    /// 当前会话嵌套深度；由 Supervisor 从 SessionSpec metadata 恢复。
    pub depth: u32,
    /// 会话记忆；Bot owner 始终有 Bot scope，项目 scope 由项目开关决定。
    pub memory: Option<SessionMemory>,
}

/// worker 的 durable 回报。
pub struct WorkerEvent {
    pub turn_id: TurnId,
    pub epoch: u64,
    pub report: WorkerReport,
}

/// worker panic 回报；迟到按 epoch 丢弃。
pub struct WorkerPanicked {
    pub turn_id: TurnId,
    pub epoch: u64,
    pub message: String,
}

/// 审批超时定时器回报。
pub struct ApprovalTimedOut {
    pub approval_id: ApprovalId,
}

/// drain deadline：active 仍未结束则取消。
pub struct DrainDeadline;

/// writer flush 完成。
pub struct DrainFlushed;

impl Message<DrainDeadline> for SessionActor {
    type Reply = ();

    async fn handle(
        &mut self,
        _msg: DrainDeadline,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        if self.state.status == SessionStatus::Draining && self.state.active.is_some() {
            self.cancel_active(CancelReason::Shutdown, false);
        }
    }
}

impl Message<DrainFlushed> for SessionActor {
    type Reply = ();

    async fn handle(
        &mut self,
        _msg: DrainFlushed,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.state.drained = true;
    }
}

/// Session 的 actor 状态。
pub struct SessionActor {
    pub(crate) id: SessionId,
    pub(crate) spec: SessionSpec,
    pub(crate) agent: Arc<ResolvedAgent>,
    pub(crate) bus: EventBus,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) providers: Arc<dyn ProviderResolver>,
    pub(crate) writer: WriterHandle,
    pub(crate) state: SessionState,
    pub(crate) approvals: ApprovalRegistry,
    /// 进程内 `client_msg_id` 幂等表；重试 POST 不应产生第二个 turn。
    /// 跨重启不恢复：未完成 turn 已标记 Interrupted，重试应作为新输入。
    pub(crate) accepted: HashMap<openbot_core::ClientMsgId, super::messages::Accepted>,
    pub(crate) self_ref: ActorRef<Self>,
    pub(crate) config: SessionConfig,
    pub(crate) host: Option<Arc<dyn openbot_tools::ToolHost>>,
    pub(crate) depth: u32,
    pub(crate) memory: Option<SessionMemory>,
}

impl Actor for SessionActor {
    type Args = SessionInit;
    type Error = std::convert::Infallible;

    async fn on_start(init: Self::Args, actor_ref: ActorRef<Self>) -> Result<Self, Self::Error> {
        let (notice_tx, mut notice_rx) = unbounded_channel();
        let writer = spawn_writer(
            init.id.clone(),
            init.recovery.state.last_seq,
            init.log.clone(),
            init.bus.clone(),
            init.clock.clone(),
            notice_tx,
        );
        let forward_ref = actor_ref.clone();
        tokio::spawn(async move {
            while let Some(notice) = notice_rx.recv().await {
                if forward_ref.tell(notice).await.is_err() {
                    break;
                }
            }
        });

        let interrupted = init.recovery.interrupted;
        let mut state = init.recovery.state;
        // 恢复时以事件里的会话模型为准；旧日志没有该事件时回落到创建时写入的 spec.model。
        if state.model.is_none() {
            state.model = init.spec.model.clone();
        }
        let mut actor = Self {
            id: init.id,
            spec: init.spec,
            agent: init.agent,
            bus: init.bus,
            clock: init.clock,
            providers: init.providers,
            writer,
            state,
            approvals: ApprovalRegistry::new(),
            accepted: HashMap::new(),
            self_ref: actor_ref,
            config: init.config,
            host: init.host,
            depth: init.depth,
            memory: init.memory,
        };
        actor.bootstrap(interrupted);
        Ok(actor)
    }

    async fn on_stop(
        &mut self,
        _actor_ref: WeakActorRef<Self>,
        _reason: ActorStopReason,
    ) -> Result<(), Self::Error> {
        if let Some(active) = self.state.active.take() {
            active.cancel.cancel();
        }
        self.approvals.clear();
        self.writer.shutdown();
        Ok(())
    }
}

impl Message<WriterNotice> for SessionActor {
    type Reply = ();

    async fn handle(
        &mut self,
        notice: WriterNotice,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        match notice {
            WriterNotice::Committed { seq, turns } => {
                self.state.last_seq = seq;
                if self.state.active.is_some() {
                    return;
                }
                let should_start = self
                    .state
                    .queue
                    .front()
                    .is_some_and(|queued| turns.iter().any(|turn| turn == queued.turn.id()));
                if should_start {
                    self.start_next_turn();
                }
            }
            WriterNotice::Failed { message } => {
                tracing::error!(%message, "session writer failed");
                if let Some(active) = self.state.active.take() {
                    active.cancel.cancel();
                }
                self.approvals.clear();
                self.state.status = SessionStatus::Failed;
                self.bus
                    .publish_ephemeral(openbot_core::EphemeralEvent::Status {
                        session_id: self.id.clone(),
                        turn_id: self
                            .state
                            .queue
                            .front()
                            .map(|queued| queued.turn.id().clone())
                            .unwrap_or_else(TurnId::generate),
                        state: openbot_core::TurnState::Failed,
                        message: "会话存储失败，已停止接收新输入".to_owned(),
                        can_cancel: false,
                    });
            }
        }
    }
}

pub(crate) fn terminal_payload(outcome: &TurnOutcome, final_text: String) -> EventPayload {
    match outcome {
        TurnOutcome::Completed { stop, usage } => EventPayload::TurnCompleted {
            stop: *stop,
            usage: usage.clone(),
            final_text,
        },
        TurnOutcome::Incomplete { reason, usage } => EventPayload::TurnIncomplete {
            reason: *reason,
            usage: usage.clone(),
            final_text,
        },
        TurnOutcome::Cancelled { reason, usage } => EventPayload::TurnCancelled {
            reason: *reason,
            usage: usage.clone(),
        },
        TurnOutcome::Interrupted { usage, .. } => EventPayload::TurnInterrupted {
            usage: usage.clone(),
        },
        TurnOutcome::Failed { error, usage } => EventPayload::TurnFailed {
            error: error.clone(),
            usage: usage.clone(),
        },
    }
}

/// 便利构造：审批请求的 deadline 由 actor 计算。
pub(crate) fn approval_info(
    request: ApprovalRequest,
    approval_id: ApprovalId,
    deadline_ms: u64,
) -> ApprovalInfo {
    ApprovalInfo {
        approval_id,
        call_id: request.call_id,
        tool_name: request.tool_name,
        summary: request.summary,
        risk: request.risk,
        deadline_ms,
    }
}

/// 让 commands.rs 能构造预算，避免重复字段映射。
pub(crate) fn turn_budget(limits: &openbot_core::AgentLimits) -> TurnBudget {
    TurnBudget {
        max_steps: limits.max_steps,
        max_tool_calls: limits.max_tool_calls,
        turn_timeout_ms: limits.turn_timeout_ms,
    }
}

/// 创建一个新 turn；id/epoch/created_at 由 actor 分配。
pub(crate) fn new_turn(actor: &mut SessionActor, trace_id: TraceId) -> Turn {
    let turn = Turn::new(
        TurnId::generate(),
        actor.id.clone(),
        None,
        trace_id,
        TurnKind::AgentRun,
        actor.state.next_epoch,
        turn_budget(&actor.agent.spec.limits),
        actor.clock.now_ms(),
    );
    actor.state.next_epoch = actor.state.next_epoch.saturating_add(1);
    turn
}

#[cfg(test)]
#[path = "actor_test.rs"]
mod tests;
