//! Session 持久化端口与默认实现。
//! 负责 append-only 事件日志、目录记录；不负责 seq 分配（writer 负责）。

pub mod file_log;
pub mod log;
pub mod records;

pub use file_log::FileSessionLog;
pub use log::{LogError, MemorySessionLog, SessionLog, validate_batch};
pub use records::{
    FileSessionRecordStore, MemorySessionRecordStore, RecordError, SessionRecordStore,
    SharedRecordStore,
};
