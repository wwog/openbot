use super::*;

#[test]
fn parses_add_file() {
    let patch = "*** Begin Patch\n*** Add File: src/new.rs\n+fn main() {}\n*** End Patch\n";
    let hunks = parse_patch(patch).expect("parse");
    assert_eq!(
        hunks,
        vec![Hunk::AddFile {
            path: PathBuf::from("src/new.rs"),
            contents: "fn main() {}\n".to_owned(),
        }]
    );
}

#[test]
fn parses_update_with_move_and_multiple_chunks() {
    let patch = "\
*** Begin Patch
*** Update File: old.txt
*** Move to: new.txt
@@ first
 line one
-line two
+line two changed
@@ second
 tail
*** End Patch
";
    let hunks = parse_patch(patch).expect("parse");
    assert_eq!(hunks.len(), 1);
    let Hunk::UpdateFile {
        path,
        move_to,
        chunks,
    } = &hunks[0]
    else {
        panic!("expected update");
    };
    assert_eq!(path, &PathBuf::from("old.txt"));
    assert_eq!(move_to, &Some(PathBuf::from("new.txt")));
    assert_eq!(chunks.len(), 2);
    assert_eq!(chunks[0].context.as_deref(), Some("first"));
    assert_eq!(chunks[0].old_lines, vec!["line one", "line two"]);
    assert_eq!(chunks[0].new_lines, vec!["line one", "line two changed"]);
    assert_eq!(chunks[1].old_lines, vec!["tail"]);
    assert_eq!(chunks[1].new_lines, vec!["tail"]);
}

#[test]
fn parses_delete_and_end_of_file() {
    let patch = "\
*** Begin Patch
*** Delete File: gone.txt
*** Update File: last.txt
@@
-old
+new
*** End of File
*** End Patch
";
    let hunks = parse_patch(patch).expect("parse");
    assert_eq!(
        hunks[0],
        Hunk::DeleteFile {
            path: PathBuf::from("gone.txt")
        }
    );
    let Hunk::UpdateFile { chunks, .. } = &hunks[1] else {
        panic!("expected update");
    };
    assert!(chunks[0].end_of_file);
}

#[test]
fn missing_begin_and_end_are_rejected() {
    assert_eq!(
        parse_patch("*** Add File: a\n+x\n*** End Patch").expect_err("begin"),
        ParseError::MissingBegin
    );
    assert_eq!(
        parse_patch("*** Begin Patch\n*** Add File: a\n+x\n").expect_err("end"),
        ParseError::MissingEnd
    );
}

#[test]
fn empty_patch_is_rejected() {
    assert_eq!(
        parse_patch("*** Begin Patch\n*** End Patch\n").expect_err("empty"),
        ParseError::Empty
    );
}

#[test]
fn malformed_lines_are_rejected_with_line_numbers() {
    let err = parse_patch("*** Begin Patch\n*** Add File: a\nnot a plus line\n*** End Patch\n")
        .expect_err("bad add");
    assert!(matches!(err, ParseError::Invalid { line: 3, .. }));

    let err = parse_patch("*** Begin Patch\n*** Update File: a\nnot a chunk\n*** End Patch\n")
        .expect_err("bad chunk");
    assert!(matches!(err, ParseError::Invalid { line: 3, .. }));
}
