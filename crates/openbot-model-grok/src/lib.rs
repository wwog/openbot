//! grok-build sampler 的 OpenBot 适配层。
//! 负责 ModelRequest → ConversationRequest，以及 SamplingEvent → ModelEvent。
//! 不拥有会话、重试策略或工具执行；这些属于上层 TurnWorker。

mod client;
mod config;
mod convert;

pub use client::{GrokModel, GrokModelError, ModelStream};
