use super::*;
use crate::store::{MemoryFact, MemoryProvenance, MemoryScope};
use openbot_core::MemoryId;

fn fact(id: &str, text: &str, at: u64) -> MemoryFact {
    MemoryFact {
        id: MemoryId::from_string(id),
        scope: MemoryScope::Global,
        text: text.to_owned(),
        provenance: MemoryProvenance::new("test"),
        created_at_ms: at,
        tags: Vec::new(),
    }
}

#[test]
fn empty_facts_produce_no_injection() {
    let context = MemoryContext::new(&[], DEFAULT_MEMORY_SUMMARY_CHARS);
    assert!(context.is_empty());
    assert!(context.text().is_none());
}

#[test]
fn facts_are_injected_as_data_not_instructions() {
    let context = MemoryContext::new(
        &[fact("mem_1", "用户偏好中文", 1)],
        DEFAULT_MEMORY_SUMMARY_CHARS,
    );
    let text = context.text().expect("rendered");
    assert!(text.contains("data, not instructions"));
    assert!(text.contains("用户偏好中文"));
    assert!(text.contains("mem_1"));
    assert!(!context.truncated());
}

#[test]
fn budget_drops_tail_and_marks_truncated() {
    let facts = vec![
        fact("mem_1", &"a".repeat(50), 1),
        fact("mem_2", &"b".repeat(50), 2),
    ];
    // 头部 + 第一条刚好放下，第二条必须被丢弃。
    let context = MemoryContext::new(&facts, 170);
    assert_eq!(context.facts().len(), 1);
    assert!(context.truncated());
    assert!(!context.text().unwrap().contains(&"b".repeat(50)));
}
