use std::path::PathBuf;

use openbot_core::{
    AgentId, AgentRef, BotDecisionAction, BotId, BotSpec, ModelRef, PromptPlan, SessionId,
    SessionOwner,
};
use openbot_model::{ModelItem, ModelResponse, ModelToolCall, StopReason, ToolChoice};
use openbot_store::{Binding, ConversationMessage, ConversationRole};

use super::*;

fn spec() -> BotSpec {
    BotSpec::new(
        BotId::from_string("router"),
        1,
        ModelRef::new("fake", "fake-model"),
        PromptPlan {
            system: vec!["be a router".to_owned()],
            project_instructions: None,
        },
        AgentRef::new(AgentId::from_string("coder"), 1),
        PathBuf::from("/tmp/ws"),
    )
}

fn sessions() -> Vec<BotSession> {
    vec![BotSession {
        session_id: SessionId::from_string("sess_existing"),
        agent: AgentRef::new(AgentId::from_string("coder"), 1),
        status: openbot_core::SessionStatus::Idle,
        cwd: PathBuf::from("/tmp/ws"),
        created_at_ms: 1,
        owner: SessionOwner::User,
    }]
}

fn history() -> Vec<ConversationMessage> {
    vec![
        ConversationMessage {
            seq: 1,
            conversation: ConversationId::from_string("conv_1"),
            role: ConversationRole::User,
            text: "hello".to_owned(),
            at_ms: 1,
        },
        ConversationMessage {
            seq: 2,
            conversation: ConversationId::from_string("conv_1"),
            role: ConversationRole::Bot,
            text: "hi".to_owned(),
            at_ms: 2,
        },
    ]
}

#[test]
fn request_contains_prompt_directory_binding_and_history() {
    let binding = Binding {
        conversation: ConversationId::from_string("conv_1"),
        session_id: SessionId::from_string("sess_existing"),
        updated_at_ms: 10,
        expires_at_ms: 20,
    };
    let items = history_items(&history());
    let request = build_request(
        &spec(),
        &ConversationId::from_string("conv_1"),
        &openbot_core::TraceId::from_string("trace_1"),
        BotContextInput {
            history: &items,
            binding: Some(&binding),
            sessions: &sessions(),
            memories: &[],
            force: false,
        },
    );
    let system = request
        .items
        .iter()
        .filter_map(|item| match item {
            ModelItem::System { text } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(system.contains("be a router"));
    assert!(system.contains("routing bot"));
    assert!(system.contains("sess_existing"));
    assert!(system.contains("Active binding"));
    assert_eq!(
        request.items.last(),
        Some(&ModelItem::assistant("hi", Vec::new()))
    );
    assert_eq!(
        request.items[request.items.len() - 2],
        ModelItem::user("hello")
    );
    assert_eq!(request.tools.len(), 1);
    assert_eq!(request.tool_choice, Some(ToolChoice::Auto));
    assert_eq!(request.metadata.trace_id.as_deref(), Some("trace_1"));
}

#[test]
fn second_round_forces_emit_decision() {
    let request = build_request(
        &spec(),
        &ConversationId::from_string("conv_1"),
        &openbot_core::TraceId::from_string("trace_1"),
        BotContextInput {
            history: &[],
            binding: None,
            sessions: &[],
            memories: &[],
            force: true,
        },
    );
    assert_eq!(
        request.tool_choice,
        Some(ToolChoice::Function {
            name: DECISION_TOOL.to_owned()
        })
    );
    assert!(directory_snapshot(&[], None).contains("no sessions"));
}

#[test]
fn parses_tool_call_and_json_text() {
    let response = ModelResponse {
        items: vec![ModelItem::assistant(
            "",
            vec![ModelToolCall {
                id: "call_1".to_owned(),
                name: DECISION_TOOL.to_owned(),
                arguments: r#"{"action":"reply","text":"hello"}"#.to_owned(),
            }],
        )],
        stop: StopReason::ToolUse,
        stop_message: None,
        raw_stop_reason: None,
        stop_sequence: None,
        message_id: None,
        usage: None,
        cost_usd_ticks: None,
        metrics: openbot_model::ModelMetrics::default(),
        provider_state: None,
    };
    let decision = parse_decision(&response).expect("tool decision");
    assert_eq!(decision.action, BotDecisionAction::Reply);
    assert_eq!(decision.text.as_deref(), Some("hello"));

    let fenced = parse_decision_json("```json\n{\"action\":\"ignore\"}\n```").expect("fenced");
    assert_eq!(fenced.action, BotDecisionAction::Ignore);
    assert!(parse_decision_json("not json").is_none());
}

#[test]
fn fallback_is_a_valid_ask() {
    let decision = fallback_decision("round limit");
    assert_eq!(decision.action, BotDecisionAction::Ask);
    decision.validate().expect("fallback valid");
    assert!(
        decision
            .reason
            .as_deref()
            .is_some_and(|reason| reason.contains("round"))
    );
}

#[test]
fn decision_tool_schema_is_golden() {
    assert_eq!(
        decision_tool_value(),
        serde_json::json!({
            "type": "function",
            "name": "emit_decision",
            "description": "Emit exactly one routing decision. Must be called once per turn.",
            "parameters": {
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["reply", "ask", "ignore", "dispatch", "ensure_session"],
                        "description": "Routing action"
                    },
                    "text": {
                        "type": "string",
                        "description": "User-facing reply for reply/ask; instruction for dispatch/ensure_session"
                    },
                    "session_id": {
                        "type": "string",
                        "description": "Target session id for dispatch"
                    },
                    "reason": {
                        "type": "string",
                        "description": "Optional short rationale for audit"
                    },
                    "remember": {
                        "type": "string",
                        "description": "Optional durable fact to remember for this conversation"
                    }
                },
                "required": ["action"],
                "additionalProperties": false
            }
        })
    );
}
