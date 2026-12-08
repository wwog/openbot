use super::*;

#[test]
fn explicit_preferences_become_candidates() {
    let candidates =
        extract_turn_candidates("以后都用中文回答。这个函数叫什么？下次记得先跑测试！");
    assert_eq!(candidates.len(), 2);
    assert!(candidates[0].contains("以后都用中文回答"));
    assert!(candidates[1].contains("下次记得先跑测试"));
}

#[test]
fn neutral_request_is_not_memorized() {
    assert!(extract_turn_candidates("查看一下这个仓库的构建脚本。").is_empty());
    assert!(extract_turn_candidates("").is_empty());
}

#[test]
fn english_cues_are_supported() {
    let candidates = extract_turn_candidates("Always use pnpm in this project.");
    assert_eq!(candidates.len(), 1);
    assert!(candidates[0].contains("pnpm"));
}

#[test]
fn duplicates_are_removed_and_candidates_are_bounded() {
    let candidates =
        extract_turn_candidates("记住 A。记住 A。记住 B。记住 C。记住 D。记住 E。记住 F。");
    assert_eq!(candidates.len(), MAX_CANDIDATES_PER_TURN);
    let unique = candidates
        .iter()
        .cloned()
        .collect::<std::collections::HashSet<_>>();
    assert_eq!(unique.len(), candidates.len());
}
