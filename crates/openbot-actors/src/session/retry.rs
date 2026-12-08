//! 采样重试退避：优先 Retry-After，否则指数退避 + 抖动。
//! 移植自 grok-build `xai-grok-sampler/src/retry.rs` 的 `retry_after_or_backoff`。
//! 只计算等待时间；是否重试仍由 worker 的 retryable/emitted 决定。

use std::time::Duration;

/// 与 grok 一致的上限；避免恶意 Retry-After 把 turn 挂死。
pub(crate) const MAX_RETRY_BACKOFF: Duration = Duration::from_secs(30);

pub(crate) fn retry_after_or_backoff(
    attempt: u32,
    base_ms: u64,
    retry_after: Option<Duration>,
) -> Duration {
    match retry_after.filter(|delay| !delay.is_zero()) {
        // 抖动后再 clamp：MAX 是硬上限，不能因为 ±20% jitter 突破。
        Some(delay) => jitter_backoff(delay.min(MAX_RETRY_BACKOFF)).min(MAX_RETRY_BACKOFF),
        None => exponential_backoff(attempt, base_ms),
    }
}

fn exponential_backoff(attempt: u32, base_ms: u64) -> Duration {
    let shift = attempt.saturating_sub(1).min(7);
    let base = base_ms.max(1).saturating_mul(1_u64 << shift);
    jitter_backoff(Duration::from_millis(base).min(MAX_RETRY_BACKOFF)).min(MAX_RETRY_BACKOFF)
}

/// ±20% 抖动；用进程内序号与线程 id 打散并发重试，无需额外随机源依赖。
fn jitter_backoff(base: Duration) -> Duration {
    use std::hash::{Hash, Hasher};
    use std::sync::atomic::{AtomicU64, Ordering};

    static JITTER_SEQ: AtomicU64 = AtomicU64::new(0);

    let base_ms = u64::try_from(base.as_millis()).unwrap_or(u64::MAX);
    if base_ms == 0 {
        return Duration::ZERO;
    }
    let jitter_range = base_ms / 5;
    let mut hasher = std::hash::DefaultHasher::new();
    JITTER_SEQ.fetch_add(1, Ordering::Relaxed).hash(&mut hasher);
    std::thread::current().id().hash(&mut hasher);
    let jitter = hasher.finish() % (jitter_range * 2 + 1);
    Duration::from_millis(base_ms - jitter_range + jitter)
}

#[cfg(test)]
#[path = "retry_test.rs"]
mod tests;
