use super::*;

fn ctx(dir: &std::path::Path) -> ToolContext {
    ToolContext::new(dir)
}

async fn run(dir: &std::path::Path, patch: &str) -> Result<ToolOutput, ToolError> {
    ApplyPatchTool::new()
        .execute(ctx(dir), json!({ "patch": patch }))
        .await
}

#[tokio::test]
async fn add_file_creates_parent_directories() {
    let dir = tempfile::tempdir().expect("tempdir");
    let output = run(
        dir.path(),
        "*** Begin Patch\n*** Add File: src/lib.rs\n+pub fn one() {}\n+pub fn two() {}\n*** End Patch\n",
    )
    .await
    .expect("apply");
    assert!(output.text_content().contains("1 added"));
    assert_eq!(
        std::fs::read_to_string(dir.path().join("src/lib.rs")).expect("read"),
        "pub fn one() {}\npub fn two() {}\n"
    );
}

#[tokio::test]
async fn update_applies_multiple_chunks_in_order() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("code.txt");
    std::fs::write(&path, "a\nb\nc\nd\n").expect("write");
    run(
        dir.path(),
        "*** Begin Patch\n*** Update File: code.txt\n@@\n a\n-b\n+B\n@@\n c\n-d\n+D\n*** End Patch\n",
    )
    .await
    .expect("apply");
    assert_eq!(
        std::fs::read_to_string(&path).expect("read"),
        "a\nB\nc\nD\n"
    );
}

#[tokio::test]
async fn delete_and_move_are_applied() {
    let dir = tempfile::tempdir().expect("tempdir");
    let old = dir.path().join("old.txt");
    std::fs::write(&old, "old\n").expect("write");
    std::fs::write(dir.path().join("gone.txt"), "bye\n").expect("write");
    run(
        dir.path(),
        "*** Begin Patch\n*** Delete File: gone.txt\n*** Update File: old.txt\n*** Move to: new.txt\n@@\n-old\n+new\n*** End Patch\n",
    )
    .await
    .expect("apply");
    assert!(!dir.path().join("gone.txt").exists());
    assert!(!old.exists());
    assert_eq!(
        std::fs::read_to_string(dir.path().join("new.txt")).expect("read"),
        "new\n"
    );
}

#[tokio::test]
async fn crlf_is_preserved() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("windows.txt");
    std::fs::write(&path, "one\r\ntwo\r\n").expect("write");
    run(
        dir.path(),
        "*** Begin Patch\n*** Update File: windows.txt\n@@\n two\n+three\n*** End Patch\n",
    )
    .await
    .expect("apply");
    assert_eq!(
        std::fs::read_to_string(&path).expect("read"),
        "one\r\ntwo\r\nthree\r\n"
    );
}

#[tokio::test]
async fn update_can_insert_into_empty_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("empty.txt");
    std::fs::write(&path, "").expect("write");
    run(
        dir.path(),
        "*** Begin Patch\n*** Update File: empty.txt\n@@\n+first\n*** End Patch\n",
    )
    .await
    .expect("apply");
    assert_eq!(std::fs::read_to_string(&path).expect("read"), "first\n");
}

#[tokio::test]
async fn path_escape_is_rejected() {
    let dir = tempfile::tempdir().expect("tempdir");
    let err = run(
        dir.path(),
        "*** Begin Patch\n*** Add File: ../evil.txt\n+no\n*** End Patch\n",
    )
    .await
    .expect_err("escape");
    assert!(matches!(err, ToolError::InvalidArgs(_)));
}

#[tokio::test]
async fn context_mismatch_leaves_file_untouched() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("code.txt");
    std::fs::write(&path, "actual\n").expect("write");
    let err = run(
        dir.path(),
        "*** Begin Patch\n*** Update File: code.txt\n@@\n-expected\n+changed\n*** End Patch\n",
    )
    .await
    .expect_err("mismatch");
    assert!(matches!(err, ToolError::InvalidArgs(_)));
    assert_eq!(std::fs::read_to_string(&path).expect("read"), "actual\n");
}

#[tokio::test]
async fn adding_an_existing_file_is_rejected() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("exists.txt"), "already").expect("write");
    let err = run(
        dir.path(),
        "*** Begin Patch\n*** Add File: exists.txt\n+new\n*** End Patch\n",
    )
    .await
    .expect_err("exists");
    assert!(matches!(err, ToolError::InvalidArgs(_)));
}

#[tokio::test]
async fn same_path_twice_is_rejected() {
    let dir = tempfile::tempdir().expect("tempdir");
    let err = run(
        dir.path(),
        "*** Begin Patch\n*** Add File: a.txt\n+one\n*** Add File: a.txt\n+two\n*** End Patch\n",
    )
    .await
    .expect_err("duplicate path");
    assert!(matches!(err, ToolError::InvalidArgs(_)));
}

#[tokio::test]
async fn end_of_file_mismatch_is_rejected() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("code.txt");
    std::fs::write(&path, "a\nb\n").expect("write");
    let err = run(
        dir.path(),
        "*** Begin Patch\n*** Update File: code.txt\n@@\n-a\n+A\n*** End of File\n*** End Patch\n",
    )
    .await
    .expect_err("not eof");
    assert!(matches!(err, ToolError::InvalidArgs(_)));
    assert_eq!(std::fs::read_to_string(&path).expect("read"), "a\nb\n");
}

#[test]
fn apply_patch_schema_is_golden() {
    let definition = ApplyPatchTool::new().definition();
    assert_eq!(
        serde_json::to_value(definition).expect("schema"),
        json!({
            "type": "function",
            "name": "apply_patch",
            "description": "Apply a codex-style patch (*** Begin Patch ... *** End Patch) to files in the workspace.",
            "parameters": {
                "type": "object",
                "properties": {
                    "patch": { "type": "string", "description": "Patch text using the codex apply_patch grammar" }
                },
                "required": ["patch"],
                "additionalProperties": false
            }
        })
    );
}
