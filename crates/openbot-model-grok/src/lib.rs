//! grok-build sampler 的 OpenBot 适配层。
//! 负责能力预检、ModelRequest → ConversationRequest、SamplingEvent → ModelEvent。
//! 不拥有会话、重试策略或工具执行；这些属于上层 TurnWorker。

mod capabilities;
mod client;
mod config;
mod convert_event;
mod convert_request;
mod convert_response;

pub use client::{GrokModel, GrokModelError};
