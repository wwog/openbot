//! OpenBot 的模型协议中立类型。
//! 只定义请求、流事件和用量，不包含 HTTP、鉴权或 provider 客户端。
//! 具体协议适配器在 openbot-model-grok，负责把 provider 事件映射到这里。

mod types;

pub use types::{
    ChatMessage, ChatRole, ModelConfig, ModelEvent, ModelProtocol, ModelRequest, ModelToolCall,
    ModelUsage, ToolChoice, ToolDefinition,
};
