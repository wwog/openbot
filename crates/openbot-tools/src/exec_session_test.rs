use super::*;

#[test]
fn session_keys_are_scoped() {
    assert_ne!(session_key("a", 1), session_key("b", 1));
    assert_eq!(session_key("a", 1), "a:1");
}

#[test]
fn output_budget_keeps_head_and_tail_on_utf8_boundary() {
    let mut output = OutputBuffer {
        pending: HeadTailBuffer::new(4),
        total_bytes: 0,
        truncated: false,
    };
    push_bounded(&mut output, "abcdef");
    let text = output.pending.take();
    assert!(text.starts_with("ab"), "{text}");
    assert!(text.ends_with("ef"), "{text}");
    assert!(text.contains("bytes omitted"), "{text}");
    assert!(output.truncated);

    let mut output = OutputBuffer {
        pending: HeadTailBuffer::new(9),
        total_bytes: 0,
        truncated: false,
    };
    push_bounded(&mut output, "你好世界");
    let text = output.pending.take();
    assert!(text.starts_with('你'), "{text}");
    assert!(text.ends_with('界'), "{text}");
    assert!(!text.contains('\u{FFFD}'), "{text}");
    assert!(output.truncated);
}

#[test]
fn partial_utf8_is_buffered_across_chunks() {
    let mut pending = vec![0xE4];
    assert_eq!(take_valid_utf8(&mut pending), "");
    assert_eq!(pending, vec![0xE4]);
    pending.extend_from_slice(&[0xBD, 0xA0]);
    assert_eq!(take_valid_utf8(&mut pending), "你");
    assert!(pending.is_empty());
}
