use super::*;
use axum::http::{HeaderMap, HeaderValue};

#[test]
fn bearer_header_is_case_insensitive_and_trimmed() {
    let mut headers = HeaderMap::new();
    headers.insert("authorization", HeaderValue::from_static("Bearer  abc  "));
    assert_eq!(bearer_token(&headers), Some("abc"));

    headers.insert("authorization", HeaderValue::from_static("bearer xyz"));
    assert_eq!(bearer_token(&headers), Some("xyz"));

    headers.insert("authorization", HeaderValue::from_static("Basic xyz"));
    assert_eq!(bearer_token(&headers), None);

    headers.insert("authorization", HeaderValue::from_static("Bearer "));
    assert_eq!(bearer_token(&headers), None);
}

#[test]
fn token_compare_is_exact() {
    assert!(token_matches("secret", "secret"));
    assert!(!token_matches("secret", "secreT"));
    assert!(!token_matches("secret", "secret-longer"));
    assert!(!token_matches("secret", ""));
}

#[test]
fn limiter_enforces_fixed_window_and_resets() {
    let limiter = RateLimiter::new(RateLimitConfig::new(2, Duration::from_millis(40)));
    assert!(limiter.check("client").is_ok());
    assert!(limiter.check("client").is_ok());
    let retry = limiter.check("client").expect_err("limited");
    assert!(retry <= Duration::from_millis(40));
    assert!(limiter.check("other").is_ok(), "keys are independent");
    std::thread::sleep(Duration::from_millis(50));
    assert!(limiter.check("client").is_ok(), "window must reset");
}

#[test]
fn zero_limits_disable_the_limiter() {
    let limiter = RateLimiter::new(RateLimitConfig::new(0, Duration::from_secs(60)));
    for _ in 0..10 {
        assert!(limiter.check("client").is_ok());
    }
}
