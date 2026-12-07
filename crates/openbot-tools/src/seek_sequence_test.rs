//! seek_sequence 的行为锁定：精确、rstrip、trim、Unicode 归一与边界。
//! 用例移植自 codex-rs/apply-patch/src/seek_sequence.rs。

use super::seek_sequence;

fn lines(values: &[&str]) -> Vec<String> {
    values.iter().map(ToString::to_string).collect()
}

#[test]
fn exact_match_finds_sequence() {
    let source = lines(&["foo", "bar", "baz"]);
    let pattern = lines(&["bar", "baz"]);
    assert_eq!(seek_sequence(&source, &pattern, 0, false), Some(1));
}

#[test]
fn rstrip_match_ignores_trailing_whitespace() {
    let source = lines(&["foo   ", "bar\t\t"]);
    let pattern = lines(&["foo", "bar"]);
    assert_eq!(seek_sequence(&source, &pattern, 0, false), Some(0));
}

#[test]
fn trim_match_ignores_leading_and_trailing_whitespace() {
    let source = lines(&["    foo   ", "   bar\t"]);
    let pattern = lines(&["foo", "bar"]);
    assert_eq!(seek_sequence(&source, &pattern, 0, false), Some(0));
}

#[test]
fn unicode_punctuation_is_normalised() {
    let source = lines(&["let x = “hello” — done;"]);
    let pattern = lines(&["let x = \"hello\" - done;"]);
    assert_eq!(seek_sequence(&source, &pattern, 0, false), Some(0));
}

#[test]
fn eof_search_prefers_the_tail() {
    let source = lines(&["same", "middle", "same"]);
    let pattern = lines(&["same"]);
    assert_eq!(seek_sequence(&source, &pattern, 0, true), Some(2));
}

#[test]
fn pattern_longer_than_input_returns_none() {
    let source = lines(&["just one line"]);
    let pattern = lines(&["too", "many", "lines"]);
    assert_eq!(seek_sequence(&source, &pattern, 0, false), None);
}

#[test]
fn empty_pattern_is_a_noop_match() {
    let source = lines(&["a"]);
    assert_eq!(seek_sequence(&source, &[], 0, false), Some(0));
}
