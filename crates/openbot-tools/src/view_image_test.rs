use std::path::Path;

use openbot_model::{ContentPart, ImageSource};
use serde_json::json;

use super::*;
use crate::tool::Tool;

const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
];

#[tokio::test]
async fn reads_workspace_image_as_base64() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("tiny.png");
    std::fs::write(&path, PNG).expect("write");
    let output = ViewImageTool
        .execute(ToolContext::new(dir.path()), json!({ "path": "tiny.png" }))
        .await
        .expect("read");
    match &output.parts[0] {
        ContentPart::Image(image) => {
            assert_eq!(image.media_type, "image/png");
            assert!(matches!(image.source, ImageSource::Base64(_)));
        }
        other => panic!("unexpected part: {other:?}"),
    }
}

#[tokio::test]
async fn rejects_paths_outside_workspace() {
    let dir = tempfile::tempdir().expect("tempdir");
    let error = ViewImageTool
        .execute(
            ToolContext::new(dir.path()),
            json!({ "path": "/etc/passwd" }),
        )
        .await
        .expect_err("outside path must fail");
    assert!(error.to_string().contains("inside the workspace"));
}

#[tokio::test]
async fn rejects_unknown_extension() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("notes.txt"), b"hi").expect("write");
    let error = ViewImageTool
        .execute(ToolContext::new(dir.path()), json!({ "path": "notes.txt" }))
        .await
        .expect_err("text is not an image");
    assert!(error.to_string().contains("unsupported image extension"));
}

#[test]
fn base64_matches_rfc4648_padding() {
    use base64::Engine;
    let encode = |bytes: &[u8]| base64::engine::general_purpose::STANDARD.encode(bytes);
    assert_eq!(encode(b"f"), "Zg==");
    assert_eq!(encode(b"fo"), "Zm8=");
    assert_eq!(encode(b"foo"), "Zm9v");
    assert_eq!(encode(b"foobar"), "Zm9vYmFy");
}

#[test]
fn media_type_is_case_insensitive() {
    assert_eq!(
        extension_media_type(Path::new("A.JPEG")).unwrap(),
        "image/jpeg"
    );
}

#[tokio::test]
async fn rejects_extension_content_mismatch() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(
        dir.path().join("fake.png"),
        [0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10],
    )
    .expect("write");
    let error = ViewImageTool
        .execute(ToolContext::new(dir.path()), json!({ "path": "fake.png" }))
        .await
        .expect_err("jpeg bytes with png extension must fail");
    assert!(
        error.to_string().contains("does not match extension"),
        "{error}"
    );
}
