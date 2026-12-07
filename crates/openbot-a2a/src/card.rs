//! A2A Agent Card：静态能力与入口声明。
//! 声明 JSONRPC/streaming 与可选 Bearer security scheme；不包含密钥。
//! securitySchemes 为空表示部署层未启用 A2A 鉴权。

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Agent Card 中 Bearer scheme 的固定名称。
pub const BEARER_SCHEME: &str = "bearerAuth";

/// Agent Card 顶层。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AgentCard {
    pub name: String,
    pub description: String,
    pub url: String,
    pub version: String,
    #[serde(rename = "protocolVersion")]
    pub protocol_version: String,
    pub capabilities: AgentCapabilities,
    #[serde(rename = "defaultInputModes")]
    pub default_input_modes: Vec<String>,
    #[serde(rename = "defaultOutputModes")]
    pub default_output_modes: Vec<String>,
    pub skills: Vec<AgentSkill>,
    #[serde(rename = "supportedInterfaces")]
    pub supported_interfaces: Vec<AgentInterface>,
    #[serde(rename = "securitySchemes")]
    pub security_schemes: Value,
    pub security: Vec<Value>,
}

/// 能力声明；M3 不声明 streaming push。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AgentCapabilities {
    pub streaming: bool,
    #[serde(rename = "pushNotifications")]
    pub push_notifications: bool,
    #[serde(rename = "stateTransitionHistory")]
    pub state_transition_history: bool,
}

/// 技能描述。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AgentSkill {
    pub id: String,
    pub name: String,
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub examples: Vec<String>,
}

/// 支持的传输入口。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AgentInterface {
    pub url: String,
    pub transport: String,
}

impl AgentCard {
    #[must_use]
    pub fn new(
        name: impl Into<String>,
        description: impl Into<String>,
        url: impl Into<String>,
        version: impl Into<String>,
    ) -> Self {
        let url = url.into();
        Self {
            name: name.into(),
            description: description.into(),
            url: url.clone(),
            version: version.into(),
            protocol_version: "1.0".to_owned(),
            capabilities: AgentCapabilities {
                streaming: true,
                push_notifications: false,
                state_transition_history: true,
            },
            default_input_modes: vec!["text/plain".to_owned()],
            default_output_modes: vec!["text/plain".to_owned()],
            skills: vec![AgentSkill {
                id: "agent-run".to_owned(),
                name: "Run an agent turn".to_owned(),
                description: "Run one agent turn with tools and return the final text.".to_owned(),
                tags: vec!["coding".to_owned(), "tools".to_owned()],
                examples: vec!["Inspect the repository and fix the failing test.".to_owned()],
            }],
            supported_interfaces: vec![AgentInterface {
                url,
                transport: "JSONRPC".to_owned(),
            }],
            security_schemes: json!({}),
            security: Vec::new(),
        }
    }

    /// 声明 Bearer 鉴权；调用方必须同时用 `A2aEdgeConfig` 启用校验。
    #[must_use]
    pub fn with_bearer_auth(mut self) -> Self {
        self.security_schemes = json!({
            BEARER_SCHEME: {
                "type": "http",
                "scheme": "bearer",
                "bearerFormat": "opaque"
            }
        });
        self.security = vec![json!({ BEARER_SCHEME: [] })];
        self
    }
}

#[cfg(test)]
#[path = "card_test.rs"]
mod tests;
