//! 时间端口：turn 截止时间和事件时间戳都从这里取。
//! 生产用 SystemClock；测试注入 ManualClock，避免 sleep 和时钟抖动。
//! 这里只读时间，不提供 sleep/timer，等待由调用方决定。

use std::time::{SystemTime, UNIX_EPOCH};

/// 毫秒精度时钟。
pub trait Clock: Send + Sync {
    fn now_ms(&self) -> u64;
}

/// 系统时钟；只用于生产路径。
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_ms(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
            .unwrap_or(0)
    }
}
