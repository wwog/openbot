//! Session 执行面：actor、writer、worker、审批、上下文、恢复。
//! 对外只暴露命令/快照 DTO 与 actor 构造入口；内部结构不跨模块泄漏。

mod actor;
mod approvals;
mod commands;
mod context;
mod handle;
mod lifecycle;
mod memory;
mod messages;
mod recovery;
mod reports;
mod retry;
mod sampling;
mod state;
#[cfg(test)]
mod test_support;
mod worker;
mod writer;

pub use actor::{
    ApprovalTimedOut, DrainDeadline, DrainFlushed, SessionActor, SessionConfig, SessionInit,
    WorkerEvent, WorkerPanicked,
};
pub use approvals::ApprovalInfo;
pub use context::{BuiltContext, ContextBuilder};
pub use handle::{SessionHandle, SessionHandleError};
pub use memory::{SessionMemory, last_user_text};
pub use messages::{
    Accepted, ApprovalRequest, ApprovalWait, ArchiveAck, ArchiveRequest, CancelAck, CancelRequest,
    DrainRequest, EnqueueMode, EnqueueRejected, EnqueueReply, EnqueueTurn, QueryRequest,
    ResolveAck, ResolveReply, ResolveRequest, SessionCommandError, SessionSnapshot,
    SetSessionModel, SetSessionModelReply, TurnInfo,
};
pub use recovery::{RecoveredSession, recover};
pub use state::{ActiveTurn, QueuedTurn, SessionState};
pub use worker::{TurnWorker, WorkerConfig, WorkerReport};
pub use writer::{EventDraft, WriterHandle, WriterNotice, spawn_writer};
