//! HeadTailBuffer：保留头尾、预算内省略中间，且不切断 UTF-8。

use super::HeadTailBuffer;

#[test]
fn small_output_is_unchanged() {
    let mut buffer = HeadTailBuffer::new(1024);
    buffer.push_str("hello\nworld\n");
    assert_eq!(buffer.omitted_bytes(), 0);
    assert_eq!(buffer.take(), "hello\nworld\n");
}

#[test]
fn overflow_keeps_head_and_tail_with_marker() {
    let mut buffer = HeadTailBuffer::new(128);
    let head = "h".repeat(30);
    let tail = "t".repeat(30);
    buffer.push_str(&head);
    buffer.push_str(&"x".repeat(500));
    buffer.push_str(&tail);
    let text = buffer.take();
    assert!(text.starts_with(&head));
    assert!(text.ends_with(&tail));
    assert!(text.contains("bytes omitted"));
    assert!(buffer.omitted_bytes() == 0);
}

#[test]
fn take_resets_but_keeps_budget() {
    let mut buffer = HeadTailBuffer::new(64);
    buffer.push_str(&"a".repeat(200));
    let first = buffer.take();
    assert!(first.contains("bytes omitted"));
    buffer.push_str("next");
    assert_eq!(buffer.take(), "next");
}

#[test]
fn never_splits_multibyte_characters() {
    let mut buffer = HeadTailBuffer::new(64);
    buffer.push_str(&"中".repeat(100));
    let text = buffer.take();
    assert!(!text.contains('\u{FFFD}'));
    assert!(text.contains("bytes omitted"));
}
