use super::*;

#[test]
fn truncation_respects_utf8_boundaries() {
    let text = "aé😀z";
    let (truncated, cut) = truncate_utf8(text, 3);
    assert!(cut);
    assert!(text.is_char_boundary(truncated.len()));
}

#[test]
fn short_text_is_not_marked_truncated() {
    let (text, cut) = truncate_utf8("hello", 10);
    assert_eq!(text, "hello");
    assert!(!cut);
}

#[test]
fn stderr_is_labeled_and_included() {
    let (text, cut) = combine_output("out", "err", 100);
    assert!(!cut);
    assert_eq!(text, "out\n[stderr]\nerr");
}

#[test]
fn output_error_flag_is_independent_from_truncation() {
    let output = ToolOutput::error("boom");
    assert!(output.is_error);
    assert!(!output.truncated);
    assert_eq!(output.text_content(), "boom");
}
