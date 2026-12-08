// 模型注册表：骨架、明文密钥、原子更新、热更新与失效默认回退。

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::*;
use openbot_actors::agent::ProviderResolver;

fn temp_path() -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "openbot-models-{}-{nanos}-{unique}.json",
        std::process::id()
    ))
}

fn registry() -> ModelRegistry {
    ModelRegistry::load(temp_path()).expect("registry")
}

#[test]
fn first_boot_writes_skeleton_and_starts_without_a_key() {
    let registry = registry();
    let providers = registry.providers();
    assert_eq!(providers.len(), 1);
    assert_eq!(providers[0].id, "deepseek");
    assert!(providers[0].api_key.is_empty());
    let default = registry.effective_default().expect("default");
    assert_eq!(default, ModelRef::new("deepseek", "deepseek-chat"));
    assert!(
        registry.resolve(&default).is_ok(),
        "missing key must not block resolution"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(registry.path())
            .expect("metadata")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    let _ = fs::remove_file(registry.path());
}

#[test]
fn upsert_echoes_the_plaintext_key_and_keeps_it_when_omitted() {
    let registry = registry();
    let view = registry
        .upsert(ProviderDraft {
            id: Some("deepseek".to_owned()),
            name: "DeepSeek".to_owned(),
            api: "chat".to_owned(),
            base_url: "https://api.deepseek.com".to_owned(),
            api_key: Some("sk-visible".to_owned()),
            enabled: true,
            models: vec![ProviderModel::new("deepseek-chat")],
        })
        .expect("upsert");
    assert_eq!(view.api_key, "sk-visible");
    assert!(registry.resolve(&view_key()).is_ok());

    // 省略 apiKey 表示沿用旧值，避免部分客户端误清空密钥。
    let view = registry
        .upsert(ProviderDraft {
            id: Some("deepseek".to_owned()),
            name: "Renamed".to_owned(),
            api: "chat".to_owned(),
            base_url: "https://api.deepseek.com".to_owned(),
            api_key: None,
            enabled: true,
            models: vec![ProviderModel::new("deepseek-chat")],
        })
        .expect("upsert");
    assert_eq!(view.name, "Renamed");
    assert_eq!(view.api_key, "sk-visible");
    let _ = fs::remove_file(registry.path());
}

fn view_key() -> ModelRef {
    ModelRef::new("deepseek", "deepseek-chat")
}

#[test]
fn invalid_defaults_are_rejected_without_changing_the_file() {
    let registry = registry();
    let failure = registry
        .set_defaults(ModelDefaults {
            default_model: Some(ModelRef::new("deepseek", "missing")),
            fast_model: None,
        })
        .expect_err("unknown model must fail");
    assert!(failure.contains("默认模型"));
    assert_eq!(
        registry.defaults().default_model,
        Some(ModelRef::new("deepseek", "deepseek-chat"))
    );
    let _ = fs::remove_file(registry.path());
}

#[test]
fn delete_clears_defaults_that_reference_the_provider() {
    let registry = registry();
    assert!(registry.delete("deepseek").expect("delete"));
    assert_eq!(registry.defaults().default_model, None);
    assert_eq!(registry.effective_default(), None);
    assert!(!registry.delete("deepseek").expect("idempotent delete"));
    let _ = fs::remove_file(registry.path());
}

#[test]
fn external_edit_is_picked_up_after_the_poll_interval() {
    let registry = registry();
    let path = registry.path().to_path_buf();
    let mut file: ModelsFile =
        serde_json::from_str(&fs::read_to_string(&path).expect("read")).expect("parse");
    file.providers[0]
        .models
        .push(ProviderModel::new("deepseek-reasoner"));
    fs::write(&path, serde_json::to_string_pretty(&file).expect("json")).expect("write");

    // 轮询间隔 1s；显式等待后读取应看到新模型。
    std::thread::sleep(Duration::from_millis(1_050));
    assert!(
        registry
            .catalog()
            .iter()
            .any(|model| model.model == "deepseek-reasoner")
    );
    let _ = fs::remove_file(path);
}

#[test]
fn corrupted_external_edit_keeps_the_previous_snapshot() {
    let registry = registry();
    let path = registry.path().to_path_buf();
    fs::write(&path, "{ not json").expect("write");
    std::thread::sleep(Duration::from_millis(1_050));
    assert_eq!(
        registry.effective_default(),
        Some(ModelRef::new("deepseek", "deepseek-chat"))
    );
    let _ = fs::remove_file(path);
}
