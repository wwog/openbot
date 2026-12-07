//! 长期记忆：带 scope 与 provenance 的事实，recall 走关键词+时间排序。
//! 负责写入校验、作用域隔离、文件持久化；不做向量检索或模型调用。
//! Bot/Agent 只依赖 `MemoryStore` trait，后续可替换 SQLite/向量后端。

mod store;

pub use store::{
    FileMemoryStore, MemoryDraft, MemoryError, MemoryFact, MemoryProvenance, MemoryScope,
    MemoryStore, MemoryStoreMemory, SharedMemoryStore,
};
