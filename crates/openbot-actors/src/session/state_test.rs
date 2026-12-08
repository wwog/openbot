use openbot_core::{SessionId, TraceId, TurnBudget, TurnKind};
use openbot_model::{ModelItem, ModelToolCall};

use super::*;

fn turn(epoch: u64) -> Turn {
    Turn::new(
        TurnId::from_string("turn_1"),
        SessionId::from_string("sess_1"),
        None,
        TraceId::from_string("trace_1"),
        TurnKind::AgentRun,
        epoch,
        TurnBudget::default(),
        0,
    )
}

#[test]
fn current_turn_requires_matching_id_and_epoch() {
    let mut state = SessionState::new(Vec::new(), 0, SessionStatus::Active);
    state.active = Some(ActiveTurn {
        turn: turn(2),
        cancel: CancellationToken::new(),
    });
    assert!(state.is_current(&TurnId::from_string("turn_1"), 2));
    assert!(!state.is_current(&TurnId::from_string("turn_1"), 1));
    assert!(!state.is_current(&TurnId::from_string("turn_2"), 2));
}

#[test]
fn history_appends_user_assistant_and_tool_result_in_order() {
    let mut state = SessionState::new(Vec::new(), 0, SessionStatus::Active);
    state.append_user_input(&[ContentPart::Text("hi".to_owned())]);
    let call = ModelToolCall {
        id: "call_1".to_owned(),
        name: "shell".to_owned(),
        arguments: "{}".to_owned(),
    };
    let response = openbot_model::ModelResponse {
        items: vec![ModelItem::assistant("", vec![call])],
        stop: openbot_model::StopReason::ToolUse,
        stop_message: None,
        raw_stop_reason: None,
        stop_sequence: None,
        message_id: None,
        usage: None,
        cost_usd_ticks: None,
        metrics: openbot_model::ModelMetrics::default(),
        provider_state: None,
    };
    state.append_assistant_step(&response);
    state.append_tool_result("call_1".to_owned(), vec![], false);
    assert!(matches!(state.history[0], ModelItem::User { .. }));
    assert!(matches!(state.history[1], ModelItem::Assistant { .. }));
    assert!(matches!(state.history[2], ModelItem::ToolResult { .. }));
}

#[test]
fn empty_user_input_is_not_added_to_history() {
    let mut state = SessionState::new(Vec::new(), 0, SessionStatus::Active);
    state.append_user_input(&[]);
    assert!(state.history.is_empty());
}

#[test]
fn queue_depth_is_reported_after_push() {
    let mut state = SessionState::new(Vec::new(), 0, SessionStatus::Active);
    let position = state.push_queue(QueuedTurn {
        turn: turn(1),
        input: vec![],
        model: None,
    });
    assert_eq!(position, 1);
    assert_eq!(state.queue.len(), 1);
}
