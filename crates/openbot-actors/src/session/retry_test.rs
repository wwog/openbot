//! 重试退避的行为锁定：Retry-After 优先、指数退避、上限与抖动范围。

use std::time::Duration;

use super::{MAX_RETRY_BACKOFF, retry_after_or_backoff};

#[test]
fn retry_after_takes_precedence() {
    let delay = retry_after_or_backoff(1, 200, Some(Duration::from_secs(3)));
    assert!(delay >= Duration::from_millis(2400), "{delay:?}");
    assert!(delay <= Duration::from_millis(3600), "{delay:?}");
}

#[test]
fn exponential_growth_is_capped() {
    let first = retry_after_or_backoff(1, 200, None);
    let third = retry_after_or_backoff(3, 200, None);
    assert!(third > first);
    let huge = retry_after_or_backoff(30, 200, None);
    assert!(huge <= MAX_RETRY_BACKOFF, "{huge:?}");
}

#[test]
fn retry_after_is_clamped() {
    let delay = retry_after_or_backoff(1, 200, Some(Duration::from_secs(600)));
    assert!(delay <= MAX_RETRY_BACKOFF, "{delay:?}");
}

#[test]
fn zero_retry_after_falls_back_to_exponential() {
    let delay = retry_after_or_backoff(2, 200, Some(Duration::ZERO));
    assert!(delay >= Duration::from_millis(300), "{delay:?}");
}
