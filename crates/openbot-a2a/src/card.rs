//! A2A Agent Card：用官方 SDK 类型声明能力与入口。
//! 只做 OpenBot 默认卡片构造与 Bearer scheme；wire 字段全部由 `a2a-lf` 决定。
//! securitySchemes 为空表示部署层未启用 A2A 鉴权。

use std::collections::HashMap;

use a2a::agent_card::{
    AgentCapabilities, AgentCard, AgentInterface, AgentSkill, HttpAuthSecurityScheme,
    SecurityScheme,
};
use a2a::types::TRANSPORT_PROTOCOL_JSONRPC;

/// Agent Card 中 Bearer scheme 的固定名称。
pub const BEARER_SCHEME: &str = "bearerAuth";

/// 构造默认 Agent Card；协议版本由 SDK 写入每个 supportedInterfaces。
#[must_use]
pub fn agent_card(
    name: impl Into<String>,
    description: impl Into<String>,
    url: impl Into<String>,
    version: impl Into<String>,
) -> AgentCard {
    let url = url.into();
    AgentCard {
        name: name.into(),
        description: description.into(),
        version: version.into(),
        supported_interfaces: vec![AgentInterface::new(url, TRANSPORT_PROTOCOL_JSONRPC)],
        capabilities: AgentCapabilities {
            streaming: Some(true),
            push_notifications: Some(false),
            extensions: None,
            extended_agent_card: None,
        },
        default_input_modes: vec!["text/plain".to_owned()],
        default_output_modes: vec!["text/plain".to_owned()],
        skills: vec![AgentSkill {
            id: "agent-run".to_owned(),
            name: "Run an agent turn".to_owned(),
            description: "Run one agent turn with tools and return the final text.".to_owned(),
            tags: vec!["coding".to_owned(), "tools".to_owned()],
            examples: Some(vec![
                "Inspect the repository and fix the failing test.".to_owned(),
            ]),
            input_modes: None,
            output_modes: None,
            security_requirements: None,
        }],
        provider: None,
        documentation_url: None,
        icon_url: None,
        security_schemes: None,
        security_requirements: None,
        signatures: None,
    }
}

/// 声明 Bearer 鉴权；调用方必须同时用 `A2aEdgeConfig` 启用校验。
#[must_use]
pub fn with_bearer_auth(mut card: AgentCard) -> AgentCard {
    card.security_schemes = Some(HashMap::from([(
        BEARER_SCHEME.to_owned(),
        SecurityScheme::HttpAuth(HttpAuthSecurityScheme {
            scheme: "bearer".to_owned(),
            description: None,
            bearer_format: Some("opaque".to_owned()),
        }),
    )]));
    card.security_requirements = Some(vec![HashMap::from([(
        BEARER_SCHEME.to_owned(),
        Vec::new(),
    )])]);
    card
}

#[cfg(test)]
#[path = "card_test.rs"]
mod tests;
