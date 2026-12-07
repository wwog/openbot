//! SourceFile 的行尾保持与替换重建行为。

use super::SourceFile;

#[test]
fn mixed_line_endings_are_preserved_for_untouched_lines() {
    let original = "a\r\nb\nc\r\n";
    let mut file = SourceFile::parse(original);
    let lines = file.line_texts();
    assert_eq!(lines, vec!["a", "b", "c"]);
    file.apply_replacements(&[(1, 1, vec!["B".to_owned()])]);
    assert_eq!(file.into_contents(), "a\r\nB\r\nc\r\n");
}

#[test]
fn inserted_lines_use_the_first_seen_ending() {
    let original = "a\r\nb\r\n";
    let mut file = SourceFile::parse(original);
    file.apply_replacements(&[(1, 0, vec!["new".to_owned()])]);
    assert_eq!(file.into_contents(), "a\r\nnew\r\nb\r\n");
}

#[test]
fn unterminated_last_line_gets_the_preferred_ending() {
    let original = "a\nb";
    let mut file = SourceFile::parse(original);
    file.apply_replacements(&[(0, 1, vec!["A".to_owned()])]);
    assert_eq!(file.into_contents(), "A\nb\n");
}

#[test]
fn empty_file_stays_empty_without_replacements() {
    let file = SourceFile::parse("");
    assert_eq!(file.into_contents(), "");
}
