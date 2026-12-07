use super::*;

#[test]
fn agent_card_declares_bearer_security_when_enabled() {
    let card = AgentCard::new(
        "OpenBot",
        "OpenBot coding agent",
        "http://127.0.0.1:8787/a2a",
        "0.1.0",
    )
    .with_bearer_auth();
    let value = serde_json::to_value(card).expect("card");
    assert_eq!(
        value["securitySchemes"],
        json!({
            "bearerAuth": {
                "type": "http",
                "scheme": "bearer",
                "bearerFormat": "opaque"
            }
        })
    );
    assert_eq!(value["security"], json!([{ "bearerAuth": [] }]));
}

#[test]
fn agent_card_is_golden() {
    let card = AgentCard::new(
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
            "url": "http://127.0.0.1:8787/a2a",
            "version": "0.1.0",
            "protocolVersion": "1.0",
            "capabilities": {
                "streaming": true,
                "pushNotifications": false,
                "stateTransitionHistory": true
            },
            "defaultInputModes": ["text/plain"],
            "defaultOutputModes": ["text/plain"],
            "skills": [{
                "id": "agent-run",
                "name": "Run an agent turn",
                "description": "Run one agent turn with tools and return the final text.",
                "tags": ["coding", "tools"],
                "examples": ["Inspect the repository and fix the failing test."]
            }],
            "supportedInterfaces": [{
                "url": "http://127.0.0.1:8787/a2a",
                "transport": "JSONRPC"
            }],
            "securitySchemes": {},
            "security": []
        })
    );
}
