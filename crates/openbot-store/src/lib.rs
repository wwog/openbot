//! Session 持久化端口与默认实现。
//! 负责 append-only 事件日志、目录记录；不负责 seq 分配（writer 负责）。

pub mod bot_registry;
pub mod bot_store;
pub mod bot_thread;
pub mod bot_thread_log;
pub mod file_log;
pub mod log;
pub mod records;
pub mod sqlite;

pub use bot_registry::{
    BotListFilter, BotRegistry, BotRegistryError, InMemoryBotRegistry, SharedBotRegistry,
};
pub use bot_store::{
    Binding, BindingStore, BotStoreError, ConversationMessage, ConversationRole, ConversationStore,
    FileBindingStore, FileConversationStore, MemoryBindingStore, MemoryConversationStore,
    SharedBindingStore, SharedConversationStore,
};
pub use bot_thread::{
    BotThreadError, BotThreadStore, EnsuredBotThread, InMemoryBotThreadStore, SharedBotThreadStore,
};
pub use bot_thread_log::{
    BotThreadLog, BotThreadLogError, FileBotThreadLog, MemoryBotThreadLog, SharedBotThreadLog,
};
pub use file_log::FileSessionLog;
pub use log::{LogError, MemorySessionLog, SessionLog, validate_batch};
pub use records::{
    FileSessionRecordStore, MemorySessionRecordStore, RecordError, SessionRecordStore,
    SharedRecordStore,
};
pub use sqlite::{MemoryProjectStore, ProjectStore, SqliteStore};
