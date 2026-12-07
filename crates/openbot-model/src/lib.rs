//! OpenBot 的模型协议中立契约。
//! 规范会话、请求、响应、事件、错误和能力都在这里定义。
//! HTTP/鉴权/provider 映射在 openbot-model-grok，不泄漏到 core。

pub mod capabilities;
pub mod conversation;
pub mod error;
pub mod event;
pub mod provider;
pub mod request;
pub mod response;
pub mod types;

pub use capabilities::{
    HostedToolMask, ModelCapabilities, PromptCacheSupport, ReasoningSupport,
    StructuredOutputSupport, ToolChoiceModes,
};
pub use conversation::{
    ContentPart, ImageContent, ImageSource, ModelItem, ModelToolCall, ProviderState,
};
pub use error::{ErrorPhase, ModelError, ModelErrorKind};
pub use event::{DeltaChannel, DiagnosticKind, ModelEvent};
pub use provider::{ModelEventStream, ModelProvider};
pub use request::{
    CacheHints, HostedTool, LengthPolicy, ModelRequest, ReasoningEffort, RequestMetadata,
    ResponseFormat, SamplingParams, ToolChoice, ToolDefinition,
};
pub use response::{ModelMetrics, ModelResponse, ModelUsage, StopReason};
pub use types::{ModelConfig, ModelProtocol};
