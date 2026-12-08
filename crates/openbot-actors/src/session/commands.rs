//! SessionActor 的外部命令实现：Enqueue/Cancel/Resolve/Query/Archive/Approval。
//! 所有 handler 都只做状态迁移和投递 writer draft，不 await 外部 IO。
//! 事件顺序由 writer 单通道保证；worker 只通过消息回报。

use kameo::message::{Context, Message};
use openbot_core::{
    ApprovalDecision, ApprovalId, CancelReason, EventPayload, SessionStatus, TurnEvent, TurnOutcome,
};

use super::actor::{SessionActor, approval_info, new_turn, terminal_payload};
use super::approvals::ApprovalInfo;
use super::messages::{
    Accepted, ApprovalRequest, ApprovalWait, ArchiveAck, ArchiveRequest, CancelAck, CancelRequest,
    DrainRequest, EnqueueMode, EnqueueRejected, EnqueueReply, EnqueueTurn, QueryRequest,
    ResolveAck, ResolveReply, ResolveRequest, SessionCommandError, SessionSnapshot,
    SetSessionModel, SetSessionModelReply, TurnInfo,
};
use super::state::QueuedTurn;
use super::writer::EventDraft;

impl Message<EnqueueTurn> for SessionActor {
    type Reply = EnqueueReply;

    async fn handle(
        &mut self,
        msg: EnqueueTurn,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        if msg.input.is_empty() {
            return EnqueueReply {
                result: Err(EnqueueRejected::EmptyInput),
            };
        }
        if let Some(prior) = self.accepted.get(&msg.client_msg_id) {
            return EnqueueReply {
                result: Ok(prior.clone()),
            };
        }
        if !self.state.is_accepting() {
            return EnqueueReply {
                result: Err(EnqueueRejected::NotAccepting {
                    status: self.state.status,
                }),
            };
        }
        if self.state.queue.len() >= self.config.max_queue_depth {
            return EnqueueReply {
                result: Err(EnqueueRejected::QueueFull {
                    limit: self.config.max_queue_depth,
                }),
            };
        }
        // 单 turn 覆盖在入队时校验；真正的 provider 仍在 turn 启动时解析。
        if let Some(model) = &msg.model
            && self.providers.resolve(model).is_err()
        {
            return EnqueueReply {
                result: Err(EnqueueRejected::ModelUnavailable(format!(
                    "{}/{}",
                    model.provider, model.model
                ))),
            };
        }

        let interrupt = msg.mode == EnqueueMode::Interrupt;
        if interrupt {
            self.cancel_active(CancelReason::Superseded, false);
        }
        let turn = new_turn(self, msg.trace_id.clone());
        let turn_id = turn.id().clone();
        let queued = QueuedTurn {
            turn,
            input: msg.input.clone(),
            model: msg.model.clone(),
        };
        let position = if interrupt {
            self.state.queue.push_front(queued);
            1
        } else {
            self.state.push_queue(queued)
        };

        let drafts = vec![
            EventDraft::new(
                EventPayload::UserInput {
                    client_msg_id: msg.client_msg_id.clone(),
                    parts: msg.input,
                },
                Some(turn_id.clone()),
                msg.trace_id.clone(),
            ),
            EventDraft::new(
                EventPayload::TurnQueued {
                    kind: openbot_core::TurnKind::AgentRun,
                },
                Some(turn_id.clone()),
                msg.trace_id,
            ),
        ];
        if !self.writer.append(drafts, vec![turn_id.clone()]) {
            return EnqueueReply {
                result: Err(EnqueueRejected::WriterClosed),
            };
        }
        let accepted = Accepted {
            turn_id,
            client_msg_id: msg.client_msg_id,
            queue_position: position,
        };
        self.accepted
            .insert(accepted.client_msg_id.clone(), accepted.clone());
        EnqueueReply {
            result: Ok(accepted),
        }
    }
}

impl Message<CancelRequest> for SessionActor {
    type Reply = CancelAck;

    async fn handle(
        &mut self,
        msg: CancelRequest,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        let reason = msg.reason.unwrap_or(CancelReason::User);
        if let Some(target) = &msg.turn_id {
            let is_active = self
                .state
                .active
                .as_ref()
                .is_some_and(|active| active.turn.id() == target);
            let cancelled = if is_active {
                self.cancel_active(reason, true)
            } else {
                self.cancel_queued(target)
            };
            return CancelAck {
                cancelled_turn: cancelled,
            };
        }
        CancelAck {
            cancelled_turn: self.cancel_active(reason, true),
        }
    }
}

impl Message<ResolveRequest> for SessionActor {
    type Reply = ResolveReply;

    async fn handle(
        &mut self,
        msg: ResolveRequest,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        if !self
            .approvals
            .resolve(&msg.approval_id, msg.decision, msg.reason.clone())
        {
            return ResolveReply {
                result: Ok(ResolveAck { resolved: false }),
            };
        }
        let event = match msg.decision {
            ApprovalDecision::Approve => TurnEvent::Approved,
            ApprovalDecision::Deny => TurnEvent::Denied,
        };
        let trace = if let Some(active) = self.state.active.as_mut() {
            let _ = active.turn.apply(event);
            Some(active.turn.trace_id().clone())
        } else {
            None
        };
        self.writer.append(
            vec![EventDraft::new(
                EventPayload::ApprovalResolved {
                    approval_id: msg.approval_id,
                    decision: msg.decision,
                    reason: msg.reason,
                },
                self.state
                    .active
                    .as_ref()
                    .map(|active| active.turn.id().clone()),
                trace.unwrap_or_else(openbot_core::TraceId::generate),
            )],
            Vec::new(),
        );
        ResolveReply {
            result: Ok(ResolveAck { resolved: true }),
        }
    }
}

impl Message<QueryRequest> for SessionActor {
    type Reply = SessionSnapshot;

    async fn handle(
        &mut self,
        _msg: QueryRequest,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        SessionSnapshot {
            session_id: self.id.clone(),
            status: self.state.status,
            agent: self.agent.agent_ref(),
            model: self.state.model.clone(),
            queue_len: self.state.queue.len(),
            active_turn: self.state.active.as_ref().map(|active| TurnInfo {
                turn_id: active.turn.id().clone(),
                state: active.turn.state(),
                epoch: active.turn.epoch(),
                usage: active.turn.usage().clone(),
            }),
            pending_approvals: self.approvals.pending(),
            last_seq: self.state.last_seq,
            drained: self.state.drained,
        }
    }
}

impl Message<SetSessionModel> for SessionActor {
    type Reply = SetSessionModelReply;

    async fn handle(
        &mut self,
        msg: SetSessionModel,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        if self.providers.resolve(&msg.model).is_err() {
            return SetSessionModelReply {
                result: Err(SessionCommandError::Internal(format!(
                    "model {}/{} is not available",
                    msg.model.provider, msg.model.model
                ))),
            };
        }
        self.set_session_model(msg.model.clone());
        SetSessionModelReply {
            result: Ok(msg.model),
        }
    }
}

impl Message<DrainRequest> for SessionActor {
    type Reply = ();

    async fn handle(
        &mut self,
        msg: DrainRequest,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.begin_drain(msg.deadline_ms);
    }
}

impl Message<ArchiveRequest> for SessionActor {
    type Reply = ArchiveAck;

    async fn handle(
        &mut self,
        _msg: ArchiveRequest,
        ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        if self.state.status == SessionStatus::Archived {
            self.writer.shutdown();
            ctx.stop();
            return ArchiveAck { archived: false };
        }

        let mut drafts = Vec::new();
        if let Some(active) = self.state.active.take() {
            active.cancel.cancel();
            let mut turn = active.turn;
            let outcome = TurnOutcome::Cancelled {
                reason: CancelReason::Shutdown,
                usage: turn.usage().clone(),
            };
            let _ = turn.apply(TurnEvent::Finish {
                outcome: outcome.clone(),
            });
            drafts.push(EventDraft::new(
                terminal_payload(&outcome, String::new()),
                Some(turn.id().clone()),
                turn.trace_id().clone(),
            ));
        }
        while let Some(queued) = self.state.queue.pop_front() {
            let mut turn = queued.turn;
            let outcome = TurnOutcome::Cancelled {
                reason: CancelReason::Shutdown,
                usage: turn.usage().clone(),
            };
            let _ = turn.apply(TurnEvent::Finish {
                outcome: outcome.clone(),
            });
            drafts.push(EventDraft::new(
                terminal_payload(&outcome, String::new()),
                Some(turn.id().clone()),
                turn.trace_id().clone(),
            ));
        }
        self.approvals.clear();
        self.state.status = SessionStatus::Archived;
        drafts.push(EventDraft::new(
            EventPayload::SessionArchived,
            None,
            openbot_core::TraceId::generate(),
        ));
        self.writer.append(drafts, Vec::new());
        self.writer.shutdown();
        ctx.stop();
        ArchiveAck { archived: true }
    }
}

impl Message<ApprovalRequest> for SessionActor {
    type Reply = Result<ApprovalWait, SessionCommandError>;

    async fn handle(
        &mut self,
        msg: ApprovalRequest,
        ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        if !self.state.is_current(&msg.turn_id, msg.epoch) {
            return Err(SessionCommandError::UnknownTurn);
        }
        if let Some(active) = self.state.active.as_mut()
            && active.turn.apply(TurnEvent::ApprovalRequired).is_err()
        {
            return Err(SessionCommandError::Internal(
                "approval requested from invalid turn state".to_owned(),
            ));
        }

        let approval_id = ApprovalId::generate();
        let deadline_ms = self
            .clock
            .now_ms()
            .saturating_add(self.config.approval_timeout_ms);
        let info: ApprovalInfo = approval_info(msg.clone(), approval_id.clone(), deadline_ms);
        let decision = self.approvals.insert(info.clone());

        let trace = self
            .state
            .active
            .as_ref()
            .map(|active| active.turn.trace_id().clone())
            .unwrap_or_else(openbot_core::TraceId::generate);
        self.writer.append(
            vec![EventDraft::new(
                EventPayload::ApprovalRequested {
                    approval_id: approval_id.clone(),
                    call_id: info.call_id.clone(),
                    tool_name: info.tool_name.clone(),
                    summary: info.summary.clone(),
                    risk: info.risk,
                    deadline_ms,
                },
                Some(msg.turn_id.clone()),
                trace,
            )],
            Vec::new(),
        );

        let timeout_ref = ctx.actor_ref().clone();
        let timeout_id = approval_id.clone();
        let timeout_ms = self.config.approval_timeout_ms;
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(timeout_ms)).await;
            let _ = timeout_ref
                .tell(super::actor::ApprovalTimedOut {
                    approval_id: timeout_id,
                })
                .await;
        });

        Ok(ApprovalWait {
            approval_id,
            decision,
        })
    }
}
