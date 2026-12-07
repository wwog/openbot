use super::*;

#[test]
fn session_keys_are_scoped() {
    assert_ne!(session_key("a", 1), session_key("b", 1));
    assert_eq!(session_key("a", 1), "a:1");
}

#[test]
fn output_budget_truncates_on_utf8_boundary() {
    let mut output = OutputBuffer {
        pending: String::new(),
        total_bytes: 0,
        truncated: false,
    };
    push_bounded(&mut output, "abcdef", 4);
    assert_eq!(output.pending, "abcd");
    assert!(output.truncated);

    let mut output = OutputBuffer {
        pending: String::new(),
        total_bytes: 0,
        truncated: false,
    };
    push_bounded(&mut output, "你好", 4);
    assert_eq!(output.pending, "你");
    assert!(output.truncated);
}
