// 配置存储：骨架、camelCase roundtrip、校验失败不落盘。

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use super::*;

fn temp_path() -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "openbot-config-{}-{nanos}-{unique}.json",
        std::process::id()
    ))
}

fn defaults() -> AppConfig {
    AppConfig::skeleton(PathBuf::from("./data"), PathBuf::from("."))
}

#[test]
fn first_boot_writes_camel_case_skeleton() {
    let path = temp_path();
    let store = ConfigStore::load_or_create(&path, defaults()).expect("store");
    let raw = fs::read_to_string(&path).expect("read");
    assert!(raw.contains("\"dataDir\""), "{raw}");
    assert!(raw.contains("\"systemPrompt\""), "{raw}");
    assert!(raw.contains("\"codeMode\""), "{raw}");
    let config = store.get();
    assert_eq!(config.agent.id, "coder");
    assert_eq!(config.agent.approval, "on_risk");
    let _ = fs::remove_file(path);
}

#[test]
fn put_validates_before_overwriting() {
    let path = temp_path();
    let store = ConfigStore::load_or_create(&path, defaults()).expect("store");
    let mut invalid = store.get();
    invalid.limits.max_steps = 0;
    assert!(store.put(invalid).is_err());
    assert_eq!(store.get().limits.max_steps, 50);

    let mut valid = store.get();
    valid.agent.id = "reviewer".to_owned();
    store.put(valid).expect("save");
    let reloaded = ConfigStore::load_or_create(&path, defaults()).expect("reload");
    assert_eq!(reloaded.get().agent.id, "reviewer");
    let _ = fs::remove_file(path);
}

#[test]
fn invalid_bind_is_rejected() {
    let path = temp_path();
    let store = ConfigStore::load_or_create(&path, defaults()).expect("store");
    let mut invalid = store.get();
    invalid.bind = "not-an-address".to_owned();
    assert!(store.put(invalid).is_err());
    let _ = fs::remove_file(path);
}
