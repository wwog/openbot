// 模型发现地址候选：覆盖 DeepSeek Anthropic 入口、完整端点与已带版本段的 base。

use super::*;

#[test]
fn anthropic_base_with_suffix_falls_back_to_site_root() {
    let urls = discovery_urls("anthropic", "https://api.deepseek.com/anthropic");
    // 先按原 base 尝试，再回退到站点根；DeepSeek 的 /models 只在根上存在。
    assert_eq!(urls[0], "https://api.deepseek.com/anthropic/v1/models");
    assert!(urls.contains(&"https://api.deepseek.com/models".to_owned()));
    assert!(urls.contains(&"https://api.deepseek.com/v1/models".to_owned()));
}

#[test]
fn full_chat_endpoint_is_normalized_to_models() {
    let urls = discovery_urls("chat", "https://api.openai.com/v1/chat/completions");
    assert_eq!(urls[0], "https://api.openai.com/v1/models");
}

#[test]
fn base_with_version_segment_is_not_doubled() {
    let urls = discovery_urls("chat", "https://opencode.ai/zen/go/v1");
    assert_eq!(urls[0], "https://opencode.ai/zen/go/v1/models");
    assert!(
        !urls.iter().any(|url| url.contains("/v1/v1/")),
        "must not append a second version segment"
    );
}

#[test]
fn candidates_are_unique() {
    let urls = discovery_urls("anthropic", "https://api.deepseek.com/anthropic");
    let mut deduped = urls.clone();
    deduped.sort();
    deduped.dedup();
    assert_eq!(urls.len(), deduped.len());
}
