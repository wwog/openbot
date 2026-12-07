use serde_json::json;

use super::*;

#[test]
fn agent_card_declares_bearer_security_when_enabled() {
    let card = with_bearer_auth(agent_card(
        "OpenBot",
        "OpenBot coding agent",
        "http://127.0.0.1:8787/a2a",
        "0.1.0",
    ));
    let value = serde_json::to_value(card).expect("card");
    assert_eq!(
        value["securitySchemes"],
        json!({
            "bearerAuth": {
                "httpAuthSecurityScheme": {
                    "scheme": "bearer",
                    "bearerFormat": "opaque"
                }
            }
        })
    );
    assert_eq!(
        value["securityRequirements"],
        json!([{ "schemes": { "bearerAuth": {} } }])
    );
}

#[test]
fn agent_card_is_golden() {
    let card = agent_card(
        "OpenBot",
        "OpenBot coding agent",
        "http://127.0.0.1:8787/a2a",
        "0.1.0",
    );
    assert_eq!(
        serde_json::to_value(card).expect("card"),
        json!({
            "name": "OpenBot",
            "description": "OpenBot coding agent",
            "version": "0.1.0",
            "supportedInterfaces": [{
                "url": "http://127.0.0.1:8787/a2a",
                "protocolBinding": "JSONRPC",
                "protocolVersion": "1.0"
            }],
            "capabilities": {
                "streaming": true,
                "pushNotifications": false
            },
            "defaultInputModes": ["text/plain"],
            "defaultOutputModes": ["text/plain"],
            "skills": [{
                "id": "agent-run",
                "name": "Run an agent turn",
                "description": "Run one agent turn with tools and return the final text.",
                "tags": ["coding", "tools"],
                "examples": ["Inspect the repository and fix the failing test."]
            }]
        })
    );
}
