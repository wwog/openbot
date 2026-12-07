//! 类型化 ID：Session/Turn/Agent 等前缀清晰，禁止裸 String 跨层传递。
//! 生成算法只保证单进程唯一（时间 + 进程号 + 原子计数），不承担 UUID 语义。
//! 外部传入的 id 直接构造，不做格式校验；校验属于协议边缘。

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

macro_rules! id_type {
    ($(#[$meta:meta])* $name:ident, $prefix:literal) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            /// 生成一个本进程内唯一的 id。
            #[must_use]
            pub fn generate() -> Self {
                Self(generate_id($prefix))
            }

            /// 从外部输入构造；不校验前缀，便于跨语言/回放。
            #[must_use]
            pub fn from_string(value: impl Into<String>) -> Self {
                Self(value.into())
            }

            #[must_use]
            pub fn as_str(&self) -> &str {
                &self.0
            }

            #[must_use]
            pub fn is_empty(&self) -> bool {
                self.0.is_empty()
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl From<&str> for $name {
            fn from(value: &str) -> Self {
                Self::from_string(value)
            }
        }

        impl From<String> for $name {
            fn from(value: String) -> Self {
                Self::from_string(value)
            }
        }

        impl AsRef<str> for $name {
            fn as_ref(&self) -> &str {
                &self.0
            }
        }
    };
}

id_type!(
    /// 会话身份；A2A 的 contextId 直接使用它。
    SessionId,
    "sess"
);
id_type!(
    /// 一次有界执行；A2A 的 taskId 直接使用它。
    TurnId,
    "turn"
);
id_type!(AgentId, "agent");
id_type!(ApprovalId, "appr");
id_type!(TraceId, "trace");
id_type!(CommandId, "cmd");
id_type!(ClientMsgId, "cmsg");
id_type!(NodeId, "node");
id_type!(BotId, "bot");
id_type!(
    /// Bot 的会话线程 id；只用于 Bot 路由上下文，不是 Session 身份。
    ConversationId,
    "conv"
);
id_type!(ArtifactId, "art");
id_type!(MemoryId, "mem");

/// Session 固定的 Agent 版本引用。
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct AgentRef {
    pub id: AgentId,
    pub version: u32,
}

impl AgentRef {
    #[must_use]
    pub fn new(id: AgentId, version: u32) -> Self {
        Self { id, version }
    }
}

impl fmt::Display for AgentRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/v{}", self.id, self.version)
    }
}

fn generate_id(prefix: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let counter = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}_{:x}_{nanos:x}_{counter:x}", std::process::id())
}

#[cfg(test)]
#[path = "ids_test.rs"]
mod tests;
