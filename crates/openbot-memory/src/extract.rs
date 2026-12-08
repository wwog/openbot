//! 回合完成后的记忆候选抽取。
//! 只从用户输入识别显式偏好/纠正，不复制 transcript，不调用模型。
//! 返回去重后的原句；是否写入、写到哪个 scope 由调用方决定。

/// 显式记忆线索；命中任意一个才认为用户表达了需要长期保留的偏好。
const MEMORY_CUES: &[&str] = &[
    "记住",
    "记得",
    "以后",
    "今后",
    "下次",
    "不要再",
    "别再",
    "不要用",
    "偏好",
    "喜欢",
    "习惯",
    "总是",
    "永远",
    "remember",
    "from now on",
    "always",
    "never",
    "prefer",
    "don't",
    "do not",
];

const MAX_CANDIDATE_CHARS: usize = 500;
const MAX_CANDIDATES_PER_TURN: usize = 4;

/// 从用户输入抽取候选事实；按句子切分，保持原句避免二次改写。
#[must_use]
pub fn extract_turn_candidates(user_text: &str) -> Vec<String> {
    let mut candidates = Vec::new();
    for sentence in split_sentences(user_text) {
        let trimmed = sentence.trim();
        if trimmed.is_empty() || trimmed.chars().count() > MAX_CANDIDATE_CHARS {
            continue;
        }
        let lower = trimmed.to_lowercase();
        if !MEMORY_CUES.iter().any(|cue| lower.contains(cue)) {
            continue;
        }
        if candidates.iter().any(|existing| existing == trimmed) {
            continue;
        }
        candidates.push(trimmed.to_owned());
        if candidates.len() >= MAX_CANDIDATES_PER_TURN {
            break;
        }
    }
    candidates
}

fn split_sentences(text: &str) -> Vec<&str> {
    let mut sentences = Vec::new();
    let mut start = 0;
    for (index, ch) in text.char_indices() {
        if matches!(ch, '。' | '！' | '？' | '!' | '?' | '\n' | ';' | '；') {
            let end = index + ch.len_utf8();
            sentences.push(&text[start..end]);
            start = end;
        }
    }
    if start < text.len() {
        sentences.push(&text[start..]);
    }
    sentences
}

#[cfg(test)]
#[path = "extract_test.rs"]
mod tests;
