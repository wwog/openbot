use openbot_model::StopReason;

use super::*;
use crate::outcome::{CancelReason, TurnError, TurnErrorKind, TurnUsage};

fn turn() -> Turn {
    Turn::new(
        TurnId::from_string("turn_1"),
        SessionId::from_string("sess_1"),
        None,
        TraceId::from_string("trace_1"),
        TurnKind::AgentRun,
        1,
        TurnBudget::default(),
        1_000,
    )
}

fn completed(state: TurnState) -> TurnOutcome {
    TurnOutcome::Completed {
        stop: StopReason::EndTurn,
        usage: TurnUsage {
            steps: u32::from(state == TurnState::Completed),
            ..TurnUsage::default()
        },
    }
}

#[test]
fn full_legal_path_reaches_completed_once() {
    let mut turn = turn();
    assert_eq!(turn.state(), TurnState::Queued);
    turn.apply(TurnEvent::Start).expect("start");
    turn.apply(TurnEvent::ContextReady).expect("context");
    turn.apply(TurnEvent::Step {
        has_tool_calls: false,
    })
    .expect("step");
    turn.apply(TurnEvent::Finish {
        outcome: completed(TurnState::Finalizing),
    })
    .expect("commit");
    assert_eq!(turn.state(), TurnState::Completed);
    assert!(turn.outcome().is_some());

    let err = turn
        .apply(TurnEvent::Start)
        .expect_err("terminal turn must reject events");
    assert!(matches!(err, TransitionError::AlreadyTerminal { .. }));
}

#[test]
fn second_terminal_event_is_rejected() {
    let mut turn = turn();
    turn.apply(TurnEvent::Finish {
        outcome: TurnOutcome::Cancelled {
            reason: CancelReason::User,
            usage: TurnUsage::default(),
        },
    })
    .expect("cancel queued turn");
    assert_eq!(turn.state(), TurnState::Cancelled);
    let err = turn
        .apply(TurnEvent::Finish {
            outcome: TurnOutcome::Cancelled {
                reason: CancelReason::Shutdown,
                usage: TurnUsage::default(),
            },
        })
        .expect_err("second terminal");
    assert!(matches!(err, TransitionError::AlreadyTerminal { .. }));
}

#[test]
fn illegal_skip_is_rejected_without_mutating_state() {
    let mut turn = turn();
    let err = turn
        .apply(TurnEvent::ContextReady)
        .expect_err("cannot skip assembling");
    assert_eq!(
        err,
        TransitionError::InvalidTransition {
            from: TurnState::Queued,
            event: "context_ready",
        }
    );
    assert_eq!(turn.state(), TurnState::Queued);
}

#[test]
fn completed_before_finalizing_is_rejected() {
    let mut turn = turn();
    turn.apply(TurnEvent::Start).expect("start");
    turn.apply(TurnEvent::ContextReady).expect("context");
    let err = turn
        .apply(TurnEvent::Finish {
            outcome: completed(TurnState::Sampling),
        })
        .expect_err("completed needs finalizing");
    assert!(matches!(
        err,
        TransitionError::CompletedBeforeFinalizing { .. }
    ));
    assert_eq!(turn.state(), TurnState::Sampling);
}

#[test]
fn tool_path_round_trips_through_approval() {
    let mut turn = turn();
    turn.apply(TurnEvent::Start).expect("start");
    turn.apply(TurnEvent::ContextReady).expect("context");
    turn.apply(TurnEvent::Step {
        has_tool_calls: true,
    })
    .expect("tools");
    turn.apply(TurnEvent::ApprovalRequired).expect("approval");
    turn.apply(TurnEvent::Approved).expect("approved");
    turn.apply(TurnEvent::ToolResult).expect("tool result");
    turn.apply(TurnEvent::ToolsFinished).expect("tools done");
    assert_eq!(turn.state(), TurnState::Sampling);
}

#[test]
fn budget_violation_reports_timeout_before_step_cap() {
    let mut turn = Turn::new(
        TurnId::from_string("turn_1"),
        SessionId::from_string("sess_1"),
        None,
        TraceId::from_string("trace_1"),
        TurnKind::AgentRun,
        1,
        TurnBudget {
            max_steps: 1,
            max_tool_calls: 1,
            turn_timeout_ms: 100,
        },
        0,
    );
    assert_eq!(turn.budget_violation(99), None);
    turn.record_step(None);
    assert_eq!(turn.budget_violation(99), Some(IncompleteReason::MaxSteps));
    assert_eq!(turn.budget_violation(100), Some(IncompleteReason::Timeout));
}

#[test]
fn failed_outcome_requires_error_and_can_finish_from_queued() {
    let mut turn = turn();
    turn.apply(TurnEvent::Finish {
        outcome: TurnOutcome::Failed {
            error: TurnError::new(TurnErrorKind::Context, "bad context"),
            usage: TurnUsage::default(),
        },
    })
    .expect("queued turn can fail before start");
    assert_eq!(turn.state(), TurnState::Failed);
    assert!(matches!(
        turn.outcome(),
        Some(TurnOutcome::Failed { error, .. }) if error.message == "bad context"
    ));
}
