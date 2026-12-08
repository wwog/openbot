use super::*;
use crate::ids::AgentId;
use crate::outcome::{TurnError, TurnErrorKind};
use openbot_model::ModelMetrics;

fn session() -> SessionId {
    SessionId::from_string("sess_1")
}

fn envelope(payload: EventPayload) -> EventEnvelope {
    EventEnvelope::new(
        session(),
        1,
        TraceId::from_string("trace_1"),
        42,
        Some(TurnId::from_string("turn_1")),
        payload,
    )
}

#[test]
fn envelope_kind_is_derived_from_payload() {
    let env = envelope(EventPayload::UserInput {
        client_msg_id: ClientMsgId::from_string("cmsg_1"),
        parts: vec![ContentPart::Text("hello".to_owned())],
    });
    assert_eq!(env.kind, EventKind::UserInput);
    env.validate().expect("valid envelope");
}

#[test]
fn kind_payload_mismatch_is_rejected_on_validate() {
    let mut env = envelope(EventPayload::TurnCancelled {
        reason: CancelReason::User,
        usage: TurnUsage::default(),
    });
    env.kind = EventKind::TurnCompleted;
    let err = env.validate().expect_err("mismatch must fail");
    assert!(err.to_string().contains("does not match"));
}

#[test]
fn old_schema_version_is_rejected() {
    let mut env = envelope(EventPayload::SessionArchived);
    env.v = EVENT_SCHEMA_VERSION + 1;
    env.validate().expect_err("future schema");
}

#[test]
fn seq_zero_is_rejected() {
    let mut env = envelope(EventPayload::SessionArchived);
    env.seq = 0;
    env.validate().expect_err("seq must start at 1");
}

#[test]
fn terminal_events_are_exactly_the_five_outcomes() {
    let failed = EventPayload::TurnFailed {
        error: TurnError::new(TurnErrorKind::Internal, "boom"),
        usage: TurnUsage::default(),
    };
    assert!(failed.is_terminal());
    assert!(
        !EventPayload::TurnStarted {
            epoch: 1,
            agent_version: 1,
            model: "m".to_owned(),
            provider: Some("p".to_owned()),
        }
        .is_terminal()
    );
    assert!(
        EventPayload::TurnInterrupted {
            usage: TurnUsage::default()
        }
        .is_terminal()
    );
}

#[test]
fn assistant_step_roundtrips_with_authoritative_items() {
    let response = ModelResponse {
        items: vec![openbot_model::ModelItem::assistant("done", Vec::new())],
        stop: StopReason::EndTurn,
        stop_message: None,
        raw_stop_reason: Some("stop".to_owned()),
        stop_sequence: None,
        message_id: Some("msg_1".to_owned()),
        usage: None,
        cost_usd_ticks: None,
        metrics: ModelMetrics::default(),
        provider_state: None,
    };
    let env = envelope(EventPayload::AssistantStep {
        step: 1,
        response: Box::new(response),
    });
    let json = serde_json::to_string(&env).expect("serialize event");
    let back: EventEnvelope = serde_json::from_str(&json).expect("deserialize event");
    assert_eq!(back, env);
    back.validate().expect("roundtrip valid");
}

#[test]
fn session_created_keeps_path_and_agent_binding() {
    let env = envelope(EventPayload::SessionCreated {
        agent_id: AgentId::from_string("coder"),
        agent_version: 3,
        cwd: PathBuf::from("/tmp/work"),
    });
    let json = serde_json::to_value(&env).expect("to value");
    assert_eq!(json["payload"]["data"]["agent_version"], 3);
    assert_eq!(json["payload"]["data"]["cwd"], "/tmp/work");
}

#[test]
fn ephemeral_events_carry_session_id() {
    let event = EphemeralEvent::TextDelta {
        session_id: session(),
        turn_id: TurnId::from_string("turn_1"),
        item_index: 0,
        part_index: 0,
        text: "hi".to_owned(),
    };
    assert_eq!(event.session_id(), &session());
    let stream = SessionStreamEvent::Ephemeral { event };
    assert_eq!(stream.durable_seq(), None);
    assert_eq!(stream.session_id(), &session());
}

#[test]
fn user_input_event_json_is_golden() {
    let env = EventEnvelope::new(
        SessionId::from_string("sess_golden"),
        1,
        TraceId::from_string("trace_golden"),
        1_700_000_000_000,
        Some(TurnId::from_string("turn_golden")),
        EventPayload::UserInput {
            client_msg_id: ClientMsgId::from_string("cmsg_golden"),
            parts: vec![ContentPart::Text("hello".to_owned())],
        },
    );
    let json = serde_json::to_string(&env).expect("serialize golden event");
    assert_eq!(
        json,
        r#"{"v":3,"session_id":"sess_golden","seq":1,"turn_id":"turn_golden","parent_turn_id":null,"trace_id":"trace_golden","ts_ms":1700000000000,"kind":"user_input","payload":{"event":"user_input","data":{"client_msg_id":"cmsg_golden","parts":[{"type":"text","content":"hello"}]}}}"#
    );
}

#[test]
fn tool_result_event_json_is_golden() {
    let env = EventEnvelope::new(
        SessionId::from_string("sess_golden"),
        2,
        TraceId::from_string("trace_golden"),
        1_700_000_000_001,
        Some(TurnId::from_string("turn_golden")),
        EventPayload::ToolResult {
            call_id: "call_1".to_owned(),
            name: "shell".to_owned(),
            parts: vec![ContentPart::Text("ok".to_owned())],
            is_error: false,
            duration_ms: 3,
            truncated: false,
        },
    );
    let json = serde_json::to_string(&env).expect("serialize golden event");
    assert_eq!(
        json,
        r#"{"v":3,"session_id":"sess_golden","seq":2,"turn_id":"turn_golden","parent_turn_id":null,"trace_id":"trace_golden","ts_ms":1700000000001,"kind":"tool_result","payload":{"event":"tool_result","data":{"call_id":"call_1","name":"shell","parts":[{"type":"text","content":"ok"}],"is_error":false,"duration_ms":3,"truncated":false}}}"#
    );
}

#[test]
fn session_model_changed_event_json_is_golden() {
    let env = EventEnvelope::new(
        SessionId::from_string("sess_golden"),
        3,
        TraceId::from_string("trace_golden"),
        1_700_000_000_002,
        None,
        EventPayload::SessionModelChanged {
            model: crate::ModelRef::new("deepseek", "deepseek-chat"),
        },
    );
    let json = serde_json::to_string(&env).expect("serialize golden event");
    assert_eq!(
        json,
        r#"{"v":3,"session_id":"sess_golden","seq":3,"turn_id":null,"parent_turn_id":null,"trace_id":"trace_golden","ts_ms":1700000000002,"kind":"session_model_changed","payload":{"event":"session_model_changed","data":{"model":{"provider":"deepseek","model":"deepseek-chat"}}}}"#
    );
}

#[test]
fn turn_started_without_provider_remains_replayable() {
    // v2 日志里的 TurnStarted 没有 provider；新增可选字段不能破坏反序列化。
    let raw = r#"{"v":2,"session_id":"sess_golden","seq":1,"turn_id":"turn_golden","parent_turn_id":null,"trace_id":"trace_golden","ts_ms":1,"kind":"turn_started","payload":{"event":"turn_started","data":{"epoch":1,"agent_version":1,"model":"m"}}}"#;
    let env: EventEnvelope = serde_json::from_str(raw).expect("v2 event");
    let env = env.upcast_for_replay().expect("upcast");
    assert_eq!(env.v, EVENT_SCHEMA_VERSION);
    assert!(matches!(
        env.payload,
        EventPayload::TurnStarted { provider: None, .. }
    ));
}

#[test]
fn v1_log_is_upcast_to_current_schema() {
    let mut env = envelope(EventPayload::SessionArchived);
    env.v = 1;
    let upcast = env.upcast_for_replay().expect("v1 replay");
    assert_eq!(upcast.v, EVENT_SCHEMA_VERSION);
    upcast.validate().expect("upcasted current");
}

#[test]
fn schema_below_minimum_is_rejected() {
    let mut env = envelope(EventPayload::SessionArchived);
    env.v = 0;
    let err = env.upcast_for_replay().expect_err("v0");
    assert!(err.to_string().contains("unsupported replay schema"));
}
