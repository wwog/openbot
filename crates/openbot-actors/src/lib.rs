//! Actor 编排层：Supervisor、Agent、Session、SessionWriter、TurnWorker。
//! 负责生命周期、单写入点、审批、取消、恢复；不负责 HTTP/SSE 映射。

pub mod agent;
pub mod bot;
pub mod bus;
pub mod node;
pub mod session;
pub mod subagent;
pub mod supervisor;
