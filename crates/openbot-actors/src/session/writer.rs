//! SessionWriter：独占 seq，合并批次后 append + fsync，再广播 durable。
//! 负责「先落盘再发布」；actor 只投递 draft，不 await 磁盘。
//! 不负责 turn 状态机、审批或模型调用。

use std::sync::Arc;

use openbot_core::{Clock, EventEnvelope, EventPayload, SessionId, TraceId, TurnId};
use openbot_store::SessionLog;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::oneshot;

use crate::bus::EventBus;

/// 写事件草稿；seq/ts 由 writer 分配。
#[derive(Clone, Debug)]
pub struct EventDraft {
    pub payload: EventPayload,
    pub turn_id: Option<TurnId>,
    pub parent_turn_id: Option<TurnId>,
    pub trace_id: TraceId,
}

impl EventDraft {
    #[must_use]
    pub fn new(payload: EventPayload, turn_id: Option<TurnId>, trace_id: TraceId) -> Self {
        Self {
            payload,
            turn_id,
            parent_turn_id: None,
            trace_id,
        }
    }

    #[must_use]
    pub fn with_parent(mut self, parent: Option<TurnId>) -> Self {
        self.parent_turn_id = parent;
        self
    }

    fn into_envelope(self, session: &SessionId, seq: u64, now_ms: u64) -> EventEnvelope {
        EventEnvelope::new(
            session.clone(),
            seq,
            self.trace_id,
            now_ms,
            self.turn_id,
            self.payload,
        )
        .with_parent_turn(self.parent_turn_id)
    }
}

/// writer 回报；actor 用 Committed 启动已 Accepted 的 turn。
#[derive(Clone, Debug)]
pub enum WriterNotice {
    Committed { seq: u64, turns: Vec<TurnId> },
    Failed { message: String },
}

/// 非阻塞写句柄。
#[derive(Clone, Debug)]
pub struct WriterHandle {
    tx: UnboundedSender<WriterCommand>,
}

impl WriterHandle {
    /// 投递一批事件；返回 false 表示 writer 已停止。
    pub fn append(&self, drafts: Vec<EventDraft>, wake_turns: Vec<TurnId>) -> bool {
        !drafts.is_empty()
            && self
                .tx
                .send(WriterCommand::Append { drafts, wake_turns })
                .is_ok()
    }

    /// 等待此前所有事件落盘；用于 drain。返回 None 表示 writer 已停止。
    pub fn flush(&self) -> Option<oneshot::Receiver<Result<(), String>>> {
        let (ack, rx) = oneshot::channel();
        self.tx.send(WriterCommand::Flush { ack }).ok()?;
        Some(rx)
    }

    /// writer 处理完此前所有事件后退出；用于 Archive。
    pub fn shutdown(&self) -> bool {
        self.tx.send(WriterCommand::Shutdown).is_ok()
    }

    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.tx.is_closed()
    }
}

enum WriterCommand {
    Append {
        drafts: Vec<EventDraft>,
        wake_turns: Vec<TurnId>,
    },
    Flush {
        ack: oneshot::Sender<Result<(), String>>,
    },
    Shutdown,
}

/// 启动 writer task；`start_seq` 来自恢复结果。
pub fn spawn_writer(
    session: SessionId,
    start_seq: u64,
    log: Arc<dyn SessionLog>,
    bus: EventBus,
    clock: Arc<dyn Clock>,
    notices: UnboundedSender<WriterNotice>,
) -> WriterHandle {
    let (tx, rx) = unbounded_channel();
    tokio::spawn(run_writer(session, start_seq, log, bus, clock, notices, rx));
    WriterHandle { tx }
}

async fn run_writer(
    session: SessionId,
    mut last_seq: u64,
    log: Arc<dyn SessionLog>,
    bus: EventBus,
    clock: Arc<dyn Clock>,
    notices: UnboundedSender<WriterNotice>,
    mut rx: UnboundedReceiver<WriterCommand>,
) {
    while let Some(first) = rx.recv().await {
        let mut drafts = Vec::new();
        let mut wake_turns = Vec::new();
        let mut flushes = Vec::new();
        let mut shutdown = false;
        match first {
            WriterCommand::Append {
                drafts: mut first_drafts,
                wake_turns: mut first_turns,
            } => {
                drafts.append(&mut first_drafts);
                wake_turns.append(&mut first_turns);
            }
            WriterCommand::Flush { ack } => flushes.push(ack),
            WriterCommand::Shutdown => shutdown = true,
        }

        // 单批最多 256 条，避免一个热 session 饿死其它 writer 任务。
        let mut drained = 0;
        while drained < 256 {
            match rx.try_recv() {
                Ok(WriterCommand::Append {
                    drafts: mut next,
                    wake_turns: mut turns,
                }) => {
                    drafts.append(&mut next);
                    wake_turns.append(&mut turns);
                    drained += 1;
                }
                Ok(WriterCommand::Flush { ack }) => {
                    flushes.push(ack);
                    drained += 1;
                }
                Ok(WriterCommand::Shutdown) => {
                    shutdown = true;
                    break;
                }
                Err(_) => break,
            }
        }

        if !drafts.is_empty() {
            let now_ms = clock.now_ms();
            let envelopes = drafts
                .into_iter()
                .map(|draft| {
                    last_seq += 1;
                    draft.into_envelope(&session, last_seq, now_ms)
                })
                .collect::<Vec<_>>();
            if let Err(error) = log.append(&session, &envelopes).await {
                let message = error.to_string();
                let _ = notices.send(WriterNotice::Failed {
                    message: message.clone(),
                });
                for ack in flushes {
                    let _ = ack.send(Err(message.clone()));
                }
                return;
            }
            for envelope in &envelopes {
                // 发布失败只表示没有实时订阅者；落盘已完成。
                let _ = bus.publish_durable(envelope.clone());
            }
            let _ = notices.send(WriterNotice::Committed {
                seq: last_seq,
                turns: wake_turns,
            });
        }
        for ack in flushes {
            let _ = ack.send(Ok(()));
        }
        if shutdown {
            return;
        }
    }
}

#[cfg(test)]
#[path = "writer_test.rs"]
mod tests;
