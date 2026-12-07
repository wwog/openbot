use super::*;

#[test]
fn writes_reads_and_removes_inside_tempdir() {
    let dir = tempfile::tempdir().expect("tempdir");
    let dir = dir.path().canonicalize().expect("canonical");
    let path = dir.join("nested/file.txt");
    write(&path, b"hello", true).expect("write");
    assert_eq!(read_to_string(&path).expect("read"), "hello");
    remove_file(&path).expect("remove");
    assert!(!path.exists());
}

#[cfg(unix)]
#[test]
fn refuses_to_write_through_final_symlink() {
    let dir = tempfile::tempdir().expect("tempdir");
    let dir = dir.path().canonicalize().expect("canonical");
    let target = dir.join("target.txt");
    std::fs::write(&target, "target").expect("target");
    let link = dir.join("link.txt");
    std::os::unix::fs::symlink(&target, &link).expect("symlink");
    // safe_path 会解析出 target，所以这里直接模拟竞态：用未解析的 link 路径写。
    let error = write(&link, b"nope", false).expect_err("O_NOFOLLOW");
    assert!(
        matches!(
            error.raw_os_error(),
            Some(libc::ELOOP) | Some(libc::ENOTDIR)
        ),
        "{error:?}"
    );
    assert_eq!(std::fs::read_to_string(&target).expect("read"), "target");
}
