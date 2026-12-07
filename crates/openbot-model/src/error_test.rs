use super::*;

#[test]
fn error_display_has_kind_and_phase_without_secret() {
    let error = ModelError::new(ModelErrorKind::Auth, ErrorPhase::Headers, "unauthorized");
    let text = error.to_string();
    assert!(text.contains("Auth"));
    assert!(text.contains("Headers"));
    assert!(!text.contains("sk-"));
}

#[test]
fn error_can_carry_retry_metadata() {
    let mut error = ModelError::new(
        ModelErrorKind::RateLimit,
        ErrorPhase::Headers,
        "rate limited",
    );
    error.retryable = true;
    error.retry_after = Some(std::time::Duration::from_secs(2));
    assert!(error.retryable);
    assert_eq!(error.retry_after.unwrap().as_secs(), 2);
}
