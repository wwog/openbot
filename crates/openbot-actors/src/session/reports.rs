//! SessionActor 内部回报：worker durable 事件、panic、审批超时。
//! 负责 epoch 围栏、状态迁移和写事件；不执行工具或模型。
//! 迟到回报一律丢弃，保证终态恰好一次。

use kameo::message::{Context, Message};
use openbot_core::{
    ApprovalDecision, EventPayload, TraceId, TurnError, TurnErrorKind, TurnEvent, TurnOutcome,
};

use super::actor::{ApprovalTimedOut, SessionActor, WorkerEvent, WorkerPanicked};
use super::worker::WorkerReport;
use super::writer::EventDraft;

impl SessionActor {
    pub(crate) fn handle_worker_report(&mut self, event: WorkerEvent) {
        if !self.state.is_current(&event.turn_id, event.epoch) {
            // 取消/重启后的迟到回报；丢弃，不能产生第二个终态。
            return;
        }
        let trace = self
            .state
            .active
            .as_ref()
            .map(|active| active.turn.trace_id().clone())
            .unwrap_or_else(TraceId::generate);
        let turn_id = Some(event.turn_id.clone());
        match event.report {
            WorkerReport::ContextAssembled {
                token_count,
                prompt_hash,
                item_count,
                trimmed,
            } => {
                if let Some(active) = self.state.active.as_mut() {
                    let _ = active.turn.apply(TurnEvent::ContextReady);
                }
                if trimmed {
                    self.bus
                        .publish_ephemeral(openbot_core::EphemeralEvent::Status {
                            session_id: self.id.clone(),
                            turn_id: event.turn_id,
                            state: openbot_core::TurnState::Sampling,
                            message: "上下文超出预算，已丢弃最早的消息".to_owned(),
                            can_cancel: true,
                        });
                }
                self.writer.append(
                    vec![EventDraft::new(
                        EventPayload::ContextAssembled {
                            token_count,
                            prompt_hash,
                            item_count,
                        },
                        turn_id,
                        trace,
                    )],
                    Vec::new(),
                );
            }
            WorkerReport::ModelRequested {
                step,
                item_count,
                tool_count,
            } => {
                self.writer.append(
                    vec![EventDraft::new(
                        EventPayload::ModelRequested {
                            step,
                            item_count,
                            tool_count,
                        },
                        turn_id,
                        trace,
                    )],
                    Vec::new(),
                );
            }
            WorkerReport::AssistantStep { step, response } => {
                let response = *response;
                let has_tool_calls = !response.tool_calls().is_empty();
                if let Some(active) = self.state.active.as_mut() {
                    active.turn.record_step(response.usage.as_ref());
                    let _ = active.turn.apply(TurnEvent::Step { has_tool_calls });
                }
                self.state.append_assistant_step(&response);
                self.writer.append(
                    vec![EventDraft::new(
                        EventPayload::AssistantStep {
                            step,
                            response: Box::new(response),
                        },
                        turn_id,
                        trace,
                    )],
                    Vec::new(),
                );
            }
            WorkerReport::ToolCallRequested {
                call_id,
                name,
                arguments,
                risk,
                requires_approval,
            } => {
                self.writer.append(
                    vec![EventDraft::new(
                        EventPayload::ToolCallRequested {
                            call_id,
                            name,
                            arguments,
                            risk,
                            requires_approval,
                        },
                        turn_id,
                        trace,
                    )],
                    Vec::new(),
                );
            }
            WorkerReport::ToolResult {
                call_id,
                name,
                parts,
                is_error,
                duration_ms,
                truncated,
            } => {
                if let Some(active) = self.state.active.as_mut() {
                    active.turn.record_tool_call();
                    let _ = active.turn.apply(TurnEvent::ToolResult);
                }
                self.state
                    .append_tool_result(call_id.clone(), parts.clone(), is_error);
                self.writer.append(
                    vec![EventDraft::new(
                        EventPayload::ToolResult {
                            call_id,
                            name,
                            parts,
                            is_error,
                            duration_ms,
                            truncated,
                        },
                        turn_id,
                        trace,
                    )],
                    Vec::new(),
                );
            }
            WorkerReport::ToolsFinished => {
                if let Some(active) = self.state.active.as_mut() {
                    let _ = active.turn.apply(TurnEvent::ToolsFinished);
                }
            }
            WorkerReport::Finish {
                outcome,
                final_text,
            } => {
                self.apply_terminal(outcome, final_text);
            }
        }
    }
}

impl Message<WorkerEvent> for SessionActor {
    type Reply = ();

    async fn handle(
        &mut self,
        msg: WorkerEvent,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.handle_worker_report(msg);
    }
}

impl Message<WorkerPanicked> for SessionActor {
    type Reply = ();

    async fn handle(
        &mut self,
        msg: WorkerPanicked,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        if !self.state.is_current(&msg.turn_id, msg.epoch) {
            return;
        }
        self.apply_terminal(
            TurnOutcome::Failed {
                error: TurnError::new(
                    TurnErrorKind::Internal,
                    format!("worker panicked: {}", msg.message),
                ),
                usage: self
                    .state
                    .active
                    .as_ref()
                    .map(|active| active.turn.usage().clone())
                    .unwrap_or_default(),
            },
            String::new(),
        );
    }
}

impl Message<ApprovalTimedOut> for SessionActor {
    type Reply = ();

    async fn handle(
        &mut self,
        msg: ApprovalTimedOut,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        if !self.approvals.resolve(
            &msg.approval_id,
            ApprovalDecision::Deny,
            Some("approval timed out".to_owned()),
        ) {
            return;
        }
        if let Some(active) = self.state.active.as_mut() {
            let _ = active.turn.apply(TurnEvent::ApprovalTimedOut);
        }
        let trace = self
            .state
            .active
            .as_ref()
            .map(|active| active.turn.trace_id().clone())
            .unwrap_or_else(TraceId::generate);
        self.writer.append(
            vec![EventDraft::new(
                EventPayload::ApprovalResolved {
                    approval_id: msg.approval_id,
                    decision: ApprovalDecision::Deny,
                    reason: Some("approval timed out".to_owned()),
                },
                self.state
                    .active
                    .as_ref()
                    .map(|active| active.turn.id().clone()),
                trace,
            )],
            Vec::new(),
        );
    }
}
