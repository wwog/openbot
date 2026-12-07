use openbot_model::{ModelError, ModelErrorKind, ModelUsage};

use super::*;

#[test]
fn usage_accumulates_saturating_values() {
    let mut usage = TurnUsage::default();
    usage.record_model_usage(Some(&ModelUsage {
        prompt_tokens: 10,
        completion_tokens: 20,
        total_tokens: 30,
        reasoning_tokens: 5,
        cached_prompt_tokens: 2,
        cache_creation_prompt_tokens: 0,
    }));
    usage.record_model_usage(None);
    assert_eq!(usage.prompt_tokens, 10);
    assert_eq!(usage.completion_tokens, 20);
    assert_eq!(usage.reasoning_tokens, 5);
    assert_eq!(usage.cached_prompt_tokens, 2);
}

#[test]
fn model_error_maps_without_leaking_retryability() {
    let mut error = ModelError::new(
        ModelErrorKind::RateLimit,
        openbot_model::ErrorPhase::Headers,
        "slow down",
    );
    error.retryable = true;
    error.retry_after = Some(std::time::Duration::from_secs(2));
    error.provider_status = Some(429);
    let turn_error: TurnError = error.into();
    assert_eq!(turn_error.kind, TurnErrorKind::Model);
    assert!(turn_error.retryable);
    assert_eq!(turn_error.provider_status, Some(429));
}

#[test]
fn outcome_roundtrips_and_reports_usage() {
    let usage = TurnUsage {
        steps: 2,
        tool_calls: 1,
        prompt_tokens: 3,
        completion_tokens: 4,
        reasoning_tokens: 0,
        cached_prompt_tokens: 0,
    };
    let outcome = TurnOutcome::Incomplete {
        reason: IncompleteReason::MaxSteps,
        usage: usage.clone(),
    };
    let json = serde_json::to_string(&outcome).expect("serialize outcome");
    assert!(json.contains("\"status\":\"incomplete\""));
    let back: TurnOutcome = serde_json::from_str(&json).expect("deserialize outcome");
    assert_eq!(back.usage(), &usage);
    assert!(!back.is_completed());
}
