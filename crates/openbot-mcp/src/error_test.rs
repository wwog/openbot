use serde_json::json;

use super::*;

#[test]
fn error_kind_is_stable_and_independent_of_display_text() {
    let cases = [
        (
            McpError::Transport {
                message: "broken pipe".to_owned(),
            },
            "transport",
        ),
        (McpError::TransportClosed, "transport_closed"),
        (
            McpError::Timeout {
                method: "tools/call".to_owned(),
            },
            "timeout",
        ),
        (
            McpError::Cancelled {
                method: "tools/call".to_owned(),
            },
            "cancelled",
        ),
        (
            McpError::Server {
                code: -32602,
                message: "bad params".to_owned(),
                data: None,
            },
            "server",
        ),
        (
            McpError::Protocol {
                message: "junk".to_owned(),
            },
            "protocol",
        ),
        (
            McpError::UnsupportedCapability {
                capability: "tools".to_owned(),
            },
            "unsupported_capability",
        ),
        (
            McpError::UnsupportedProtocolVersion {
                version: "1999-01-01".to_owned(),
            },
            "unsupported_protocol_version",
        ),
        (
            McpError::InvalidToolName {
                name: String::new(),
            },
            "invalid_tool_name",
        ),
        (
            McpError::InvalidArguments {
                message: "not an object".to_owned(),
            },
            "invalid_arguments",
        ),
        (McpError::Closed, "closed"),
    ];

    for (error, kind) in cases {
        assert_eq!(error.kind(), kind, "unexpected kind for {error:?}");
    }
}

#[test]
fn unavailable_covers_degradable_failures_only() {
    assert!(
        McpError::UnsupportedCapability {
            capability: "tools".to_owned()
        }
        .is_unavailable()
    );
    assert!(
        McpError::Timeout {
            method: "tools/call".to_owned()
        }
        .is_unavailable()
    );
    assert!(
        !McpError::Server {
            code: -32602,
            message: "bad params".to_owned(),
            data: None,
        }
        .is_unavailable()
    );
    assert!(
        !McpError::Protocol {
            message: "junk".to_owned()
        }
        .is_unavailable()
    );
}

#[test]
fn error_serializes_with_kind_tag_for_gateway_mapping() {
    let error = McpError::Server {
        code: -32602,
        message: "bad params".to_owned(),
        data: Some(json!({ "field": "path" })),
    };

    assert_eq!(
        serde_json::to_value(&error).unwrap(),
        json!({
            "kind": "server",
            "code": -32602,
            "message": "bad params",
            "data": { "field": "path" }
        })
    );
    let roundtrip: McpError =
        serde_json::from_value(serde_json::to_value(&error).unwrap()).unwrap();
    assert_eq!(roundtrip, error);
}
