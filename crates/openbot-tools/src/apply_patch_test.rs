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
    assert!(output.text_content().contains("A src/lib.rs"));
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
async fn adding_an_existing_file_overwrites_like_codex() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("exists.txt"), "already").expect("write");
    run(
        dir.path(),
        "*** Begin Patch\n*** Add File: exists.txt\n+new\n*** End Patch\n",
    )
    .await
    .expect("overwrite");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("exists.txt")).expect("read"),
        "new\n"
    );
}

#[tokio::test]
async fn same_path_twice_applies_in_order() {
    let dir = tempfile::tempdir().expect("tempdir");
    let output = run(
        dir.path(),
        "*** Begin Patch\n*** Add File: a.txt\n+one\n*** Add File: a.txt\n+two\n*** End Patch\n",
    )
    .await
    .expect("apply");
    assert_eq!(output.text_content().matches("A a.txt").count(), 2);
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.txt")).expect("read"),
        "two\n"
    );
}

#[tokio::test]
async fn accepts_raw_freeform_and_input_object() {
    let dir = tempfile::tempdir().expect("tempdir");
    ApplyPatchTool::new()
        .execute(
            ctx(dir.path()),
            serde_json::Value::String(
                "*** Begin Patch\n*** Add File: raw.txt\n+raw\n*** End Patch\n".to_owned(),
            ),
        )
        .await
        .expect("raw");
    ApplyPatchTool::new()
        .execute(
            ctx(dir.path()),
            json!({ "input": "*** Begin Patch\n*** Add File: input.txt\n+input\n*** End Patch\n" }),
        )
        .await
        .expect("input");
    assert!(dir.path().join("raw.txt").exists());
    assert!(dir.path().join("input.txt").exists());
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
    let value = serde_json::to_value(ApplyPatchTool::new().definition()).expect("schema");
    assert_eq!(value["type"], "freeform");
    assert_eq!(value["name"], "apply_patch");
    assert_eq!(
        value["description"],
        "The `apply_patch` tool can be used to edit files. This is a FREEFORM tool, so do not wrap the patch in JSON."
    );
    let format = value["format"].as_str().expect("grammar");
    assert!(format.starts_with("start: begin_patch hunk+ end_patch"));
    assert!(format.contains("change_move: \"*** Move to: \" filename LF"));
}

#[tokio::test]
async fn absolute_paths_are_allowed_under_writable_roots() {
    let workspace = tempfile::tempdir().expect("workspace");
    let granted = tempfile::tempdir().expect("granted");
    let target = granted.path().join("granted.txt");
    let context = ToolContext::new(workspace.path()).with_security(openbot_core::SecurityProfile {
        writable_roots: vec![granted.path().to_path_buf()],
        ..openbot_core::SecurityProfile::default()
    });
    ApplyPatchTool::new()
        .execute(
            context,
            json!({
                "input": format!(
                    "*** Begin Patch\n*** Add File: {}\n+granted\n*** End Patch\n",
                    target.display()
                )
            }),
        )
        .await
        .expect("granted root");
    assert_eq!(std::fs::read_to_string(&target).expect("read"), "granted\n");
}

#[tokio::test]
async fn absolute_paths_outside_allowed_roots_are_rejected() {
    let workspace = tempfile::tempdir().expect("workspace");
    let outside = tempfile::tempdir().expect("outside");
    let target = outside.path().join("no.txt");
    let error = ApplyPatchTool::new()
        .execute(
            ToolContext::new(workspace.path()),
            json!({
                "input": format!(
                    "*** Begin Patch\n*** Add File: {}\n+nope\n*** End Patch\n",
                    target.display()
                )
            }),
        )
        .await
        .expect_err("outside");
    assert!(error.to_string().contains("workspace or writable_roots"));
}
