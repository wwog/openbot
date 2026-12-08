//! SessionActor 生命周期：队列启动、取消、终态、恢复补事件。
//! 所有方法只在 actor handler 内调用；不 await 外部 IO。
//! 写入统一经 WriterHandle，状态迁移统一经 core Turn。

use std::sync::Arc;

use openbot_core::{
    CancelReason, EventPayload, ModelRef, SessionStatus, TraceId, TurnEvent, TurnId, TurnOutcome,
};
use openbot_model::ModelProvider;
use tokio_util::sync::CancellationToken;

use super::actor::{SessionActor, WorkerPanicked, terminal_payload};
use super::state::ActiveTurn;
use super::worker::TurnWorker;
use super::writer::EventDraft;

impl SessionActor {
    pub(crate) fn bootstrap(&mut self, interrupted: Vec<TurnId>) {
        let trace = TraceId::generate();
        if self.state.last_seq == 0 {
            let drafts = vec![
                EventDraft::new(
                    EventPayload::SessionCreated {
                        agent_id: self.agent.spec.id.clone(),
                        agent_version: self.agent.spec.version,
                        cwd: self.spec.cwd.clone(),
                    },
                    None,
                    trace.clone(),
                ),
                EventDraft::new(
                    EventPayload::AgentBound {
                        agent_id: self.agent.spec.id.clone(),
                        agent_version: self.agent.spec.version,
                        content_hash: self.agent.spec.content_hash.clone(),
                    },
                    None,
                    trace,
                ),
            ];
            self.writer.append(drafts, Vec::new());
        } else if !interrupted.is_empty() || self.state.status != SessionStatus::Archived {
            let mut drafts = vec![EventDraft::new(
                EventPayload::SessionRecovered {
                    last_seq: self.state.last_seq,
                    interrupted_turns: interrupted.clone(),
                },
                None,
                trace.clone(),
            )];
            for turn_id in interrupted {
                drafts.push(EventDraft::new(
                    EventPayload::TurnInterrupted {
                        usage: openbot_core::TurnUsage::default(),
                    },
                    Some(turn_id),
                    trace.clone(),
                ));
            }
            self.writer.append(drafts, Vec::new());
        }
    }

    /// 从队列头启动下一个 turn；调用前必须没有 active。
    pub(crate) fn start_next_turn(&mut self) {
        if self.state.active.is_some() {
            return;
        }
        if !matches!(
            self.state.status,
            SessionStatus::Active | SessionStatus::Idle
        ) {
            return;
        }
        let Some(queued) = self.state.queue.pop_front() else {
            self.state.status = SessionStatus::Idle;
            return;
        };
        self.state.status = SessionStatus::Active;
        let mut turn = queued.turn;
        let _ = turn.apply(TurnEvent::Start);
        self.state.append_user_input(&queued.input);

        // 模型解析必须在 turn 启动时完成：活动 turn 不随设置热更新改变 provider。
        let (provider, model) = self.resolve_turn_model(queued.model.as_ref());
        let trace = turn.trace_id().clone();
        let turn_id = turn.id().clone();
        let epoch = turn.epoch();
        self.writer.append(
            vec![EventDraft::new(
                EventPayload::TurnStarted {
                    epoch,
                    agent_version: self.agent.spec.version,
                    model: model.model.clone(),
                    provider: Some(model.provider.clone()),
                },
                Some(turn_id.clone()),
                trace,
            )],
            Vec::new(),
        );

        let cancel = CancellationToken::new();
        self.state.active = Some(ActiveTurn {
            turn: turn.clone(),
            cancel: cancel.clone(),
        });
        let worker = TurnWorker::new(
            self.id.clone(),
            turn.clone(),
            self.agent.clone(),
            provider,
            model,
            self.self_ref.clone(),
            self.bus.clone(),
            self.state.history.clone(),
            self.spec.cwd.clone(),
            cancel,
            self.config.worker,
            self.host.clone(),
            self.depth,
            self.memory.clone(),
        );
        let handle = tokio::spawn(worker.run());
        let panic_ref = self.self_ref.clone();
        tokio::spawn(async move {
            if let Err(error) = handle.await {
                let _ = panic_ref
                    .tell(WorkerPanicked {
                        turn_id,
                        epoch,
                        message: error.to_string(),
                    })
                    .await;
            }
        });
    }

    /// 解析本 turn 使用的 provider：单 turn 覆盖 > 会话模型 > Agent 默认。
    /// 找不到时回退默认并落 `SessionModelChanged`，保证并发设置变更不会卡死会话。
    pub(crate) fn resolve_turn_model(
        &mut self,
        override_model: Option<&ModelRef>,
    ) -> (Arc<dyn ModelProvider>, ModelRef) {
        // 顺序固定：单 turn 覆盖 > 会话模型 > Agent 创建时的默认模型。
        let requested = override_model
            .cloned()
            .or_else(|| self.state.model.clone())
            .unwrap_or_else(|| self.agent.spec.model.clone());
        if let Ok(provider) = self.providers.resolve(&requested) {
            return (provider, requested);
        }
        let fallback = self
            .providers
            .default_model()
            .unwrap_or_else(|| self.agent.spec.model.clone());
        if fallback != requested
            && let Ok(provider) = self.providers.resolve(&fallback)
        {
            // 单 turn 覆盖失效只回退，不改会话选择；会话模型失效才持久化新默认。
            if override_model.is_none() {
                self.set_session_model(fallback.clone());
            }
            return (provider, fallback);
        }
        // 最后兜底：Agent 激活时已经解析过的 provider；后续采样会给出可读的模型错误。
        (self.agent.provider.clone(), self.agent.spec.model.clone())
    }

    /// 更新会话级模型并落 durable 事件；只影响之后启动的 turn。
    pub(crate) fn set_session_model(&mut self, model: ModelRef) {
        if self.state.model.as_ref() == Some(&model) {
            return;
        }
        self.state.model = Some(model.clone());
        self.writer.append(
            vec![EventDraft::new(
                EventPayload::SessionModelChanged { model },
                None,
                TraceId::generate(),
            )],
            Vec::new(),
        );
    }

    /// 取消 active；`start_next` 为 false 时留给调用方安排下一 turn。
    pub(crate) fn cancel_active(
        &mut self,
        reason: CancelReason,
        start_next: bool,
    ) -> Option<TurnId> {
        let active = self.state.active.take()?;
        let turn_id = active.turn.id().clone();
        active.cancel.cancel();
        let outcome = TurnOutcome::Cancelled {
            reason,
            usage: active.turn.usage().clone(),
        };
        let mut turn = active.turn;
        let _ = turn.apply(TurnEvent::Finish {
            outcome: outcome.clone(),
        });
        self.approvals.clear();
        self.writer.append(
            vec![EventDraft::new(
                terminal_payload(&outcome, String::new()),
                Some(turn_id.clone()),
                turn.trace_id().clone(),
            )],
            Vec::new(),
        );
        if self.state.status == SessionStatus::Draining {
            self.start_drain_flush();
        } else {
            self.state.status = SessionStatus::Idle;
            if start_next {
                self.start_next_turn();
            }
        }
        Some(turn_id)
    }

    /// 取消尚未启动的 turn；已 Accepted 的 user input 保留在日志里。
    pub(crate) fn cancel_queued(&mut self, turn_id: &TurnId) -> Option<TurnId> {
        let position = self
            .state
            .queue
            .iter()
            .position(|queued| queued.turn.id() == turn_id)?;
        let queued = self.state.queue.remove(position)?;
        let mut turn = queued.turn;
        let outcome = TurnOutcome::Cancelled {
            reason: CancelReason::User,
            usage: turn.usage().clone(),
        };
        let _ = turn.apply(TurnEvent::Finish {
            outcome: outcome.clone(),
        });
        self.writer.append(
            vec![EventDraft::new(
                terminal_payload(&outcome, String::new()),
                Some(turn_id.clone()),
                turn.trace_id().clone(),
            )],
            Vec::new(),
        );
        Some(turn_id.clone())
    }

    /// 写入终态并启动下一 turn；worker 与 cancel 共用。
    pub(crate) fn apply_terminal(&mut self, outcome: TurnOutcome, final_text: String) {
        let Some(active) = self.state.active.take() else {
            return;
        };
        let turn_id = active.turn.id().clone();
        let trace = active.turn.trace_id().clone();
        active.cancel.cancel();
        let mut turn = active.turn;
        // 记忆抽取是旁路副作用：后台 task 先发起，终态仍同步落盘，不被记忆 IO 拖延。
        if let (Some(memory), Some(user_text)) = (
            self.memory.clone(),
            super::memory::last_user_text(&self.state.history),
        ) {
            let session_id = self.id.clone();
            let turn_id = turn_id.clone();
            let model = self
                .state
                .model
                .clone()
                .or_else(|| Some(self.agent.spec.model.clone()));
            let now_ms = self.clock.now_ms();
            tokio::spawn(async move {
                memory
                    .remember_turn(&session_id, &turn_id, &user_text, model, now_ms)
                    .await;
            });
        }
        if let Err(error) = turn.apply(TurnEvent::Finish {
            outcome: outcome.clone(),
        }) {
            // 状态机与 worker 回报不一致属于宿主不变量故障；日志仍要留下唯一终态。
            tracing::error!(%turn_id, %error, "invariant: worker terminal does not match turn state");
        }
        self.approvals.clear();
        self.writer.append(
            vec![EventDraft::new(
                terminal_payload(&outcome, final_text),
                Some(turn_id),
                trace,
            )],
            Vec::new(),
        );
        if self.state.status == SessionStatus::Draining {
            self.start_drain_flush();
        } else {
            self.state.status = SessionStatus::Idle;
            self.start_next_turn();
        }
    }

    /// 开始 drain：拒绝新输入、清空队列、active 继续到 deadline，然后 flush。
    pub(crate) fn begin_drain(&mut self, deadline_ms: u64) {
        if self.state.status == SessionStatus::Archived {
            self.state.drained = true;
            return;
        }
        if self.state.status == SessionStatus::Draining && self.state.drained {
            return;
        }
        self.state.status = SessionStatus::Draining;
        self.cancel_all_queued();
        if self.state.active.is_none() {
            self.start_drain_flush();
        }
        let actor = self.self_ref.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(deadline_ms)).await;
            let _ = actor.tell(super::actor::DrainDeadline).await;
        });
    }

    fn cancel_all_queued(&mut self) {
        while let Some(queued) = self.state.queue.pop_front() {
            let mut turn = queued.turn;
            let outcome = TurnOutcome::Cancelled {
                reason: CancelReason::Shutdown,
                usage: turn.usage().clone(),
            };
            let _ = turn.apply(TurnEvent::Finish {
                outcome: outcome.clone(),
            });
            self.writer.append(
                vec![EventDraft::new(
                    terminal_payload(&outcome, String::new()),
                    Some(turn.id().clone()),
                    turn.trace_id().clone(),
                )],
                Vec::new(),
            );
        }
    }

    fn start_drain_flush(&mut self) {
        if self.state.drained || self.state.drain_flush_started {
            return;
        }
        self.state.drain_flush_started = true;
        let Some(receiver) = self.writer.flush() else {
            self.state.drained = true;
            return;
        };
        let actor = self.self_ref.clone();
        tokio::spawn(async move {
            if let Ok(Err(error)) = receiver.await {
                tracing::error!(%error, "session drain flush failed");
            }
            let _ = actor.tell(super::actor::DrainFlushed).await;
        });
    }
}
