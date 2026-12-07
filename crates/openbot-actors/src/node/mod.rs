//! 远端节点：连接/心跳/租约、幂等命令、EventSink 批量回传、kameo remote 适配。
//! 分区语义是 Unreachable；终态批次必须 ack 后才结束订阅。

mod actor;
mod client;
pub mod peer;
pub mod remote;
pub mod service;
pub mod sink;
pub mod source;

pub use actor::{
    Heartbeat, NodeActor, NodeInit, NodeStatus, SubmitCommand, SubscribeToSession, Unsubscribe,
};
pub use client::RemoteSessionClient;
pub use peer::{
    EventAck, EventBatch, HeartbeatAck, NodeConnectionState, NodeError, NodePeer, NodeSnapshot,
    RemoteCommand, RemoteCommandAck, RemoteCommandEnvelope, RemoteCommandResult,
    RemoteEnqueueOutcome, SubscribeAck,
};
pub use service::SupervisorNodeService;
pub use sink::{EventSink, MemoryEventSink};
pub use source::{EventSource, SessionEventSource};
