//! A2A 边缘策略：Bearer 鉴权与固定窗口限流。
//! 负责 HTTP 前置检查；不解析任务、不持有密钥明文日志。
//! Agent Card 是公开发现入口，不在鉴权/限流范围内。

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// 边缘策略；`bearer_token=None` 表示不鉴权。
#[derive(Clone, Default)]
pub struct A2aEdgeConfig {
    pub bearer_token: Option<String>,
    pub rate_limit: Option<RateLimitConfig>,
}

impl std::fmt::Debug for A2aEdgeConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("A2aEdgeConfig")
            .field("bearer_auth", &self.bearer_token.is_some())
            .field("rate_limit", &self.rate_limit)
            .finish()
    }
}

/// 固定窗口限流配置；任一字段为 0 表示关闭。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RateLimitConfig {
    pub max_requests: u32,
    pub window: Duration,
}

impl RateLimitConfig {
    #[must_use]
    pub fn new(max_requests: u32, window: Duration) -> Self {
        Self {
            max_requests,
            window,
        }
    }
}

impl Default for RateLimitConfig {
    fn default() -> Self {
        Self::new(120, Duration::from_secs(60))
    }
}

pub(crate) struct RateLimiter {
    max_requests: u32,
    window: Duration,
    buckets: Mutex<HashMap<String, Bucket>>,
}

struct Bucket {
    started_at: Instant,
    count: u32,
}

impl RateLimiter {
    pub(crate) fn new(config: RateLimitConfig) -> Self {
        Self {
            max_requests: config.max_requests,
            window: config.window,
            buckets: Mutex::new(HashMap::new()),
        }
    }

    /// 返回 Err 时携带建议的重试等待时间。
    pub(crate) fn check(&self, key: &str) -> Result<(), Duration> {
        if self.max_requests == 0 || self.window.is_zero() {
            return Ok(());
        }
        let now = Instant::now();
        let mut buckets = self.buckets.lock().expect("a2a rate limit poisoned");
        if buckets.len() > 1024 {
            buckets.retain(|_, bucket| now.duration_since(bucket.started_at) < self.window);
        }
        let bucket = buckets.entry(key.to_owned()).or_insert(Bucket {
            started_at: now,
            count: 0,
        });
        let elapsed = now.duration_since(bucket.started_at);
        if elapsed >= self.window {
            bucket.started_at = now;
            bucket.count = 1;
            return Ok(());
        }
        if bucket.count < self.max_requests {
            bucket.count += 1;
            return Ok(());
        }
        Err(self.window.saturating_sub(elapsed))
    }
}

/// 解析 `Authorization: Bearer <token>`，scheme 大小写不敏感。
pub(crate) fn bearer_token(headers: &axum::http::HeaderMap) -> Option<&str> {
    let value = headers
        .get(axum::http::header::AUTHORIZATION)?
        .to_str()
        .ok()?;
    let (scheme, token) = value.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let token = token.trim();
    (!token.is_empty()).then_some(token)
}

/// 常量时间比较；长度差异仍会提前返回，token 长度不是秘密。
pub(crate) fn token_matches(expected: &str, provided: &str) -> bool {
    let expected = expected.as_bytes();
    let provided = provided.as_bytes();
    if expected.len() != provided.len() {
        return false;
    }
    expected
        .iter()
        .zip(provided)
        .fold(0_u8, |diff, (left, right)| diff | (left ^ right))
        == 0
}

#[cfg(test)]
#[path = "edge_test.rs"]
mod tests;
