//! 长期记忆：带 scope 与 provenance 的事实，recall 走关键词+时间排序。
//! 负责写入校验、作用域隔离、文件持久化、有界上下文渲染与回合候选抽取；
//! 不做向量检索、模型调用，也不依赖 Session/Agent/Bot 的运行时逻辑。

mod context;
mod extract;
mod store;

pub use context::{DEFAULT_MEMORY_SUMMARY_CHARS, MemoryContext, render_memory_text};
pub use extract::extract_turn_candidates;
pub use store::{
    FileMemoryStore, MemoryDraft, MemoryError, MemoryFact, MemoryProvenance, MemoryScope,
    MemoryStore, MemoryStoreMemory, SharedMemoryStore,
};
