//! SKILL.md frontmatter 解析与元数据校验。
//! YAML 解析交给 `serde_yaml`（与 codex `skills/src/parser.rs` 同一做法）；
//! 这里只负责 frontmatter 边界、name 校验与 description 归一化。
//! 解析失败返回结构化错误；调用方决定跳过并记录 issue，不中断整个索引。

use std::path::PathBuf;

use serde::Deserialize;

/// skill 名称上限，对齐 Agent Skills 约定。
pub const MAX_NAME_CHARS: usize = 64;

/// 一个已索引 skill 的元数据；正文不在此结构中。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkillMetadata {
    pub name: String,
    pub description: String,
    /// `SKILL.md` 路径；用于按需加载正文。
    pub path: PathBuf,
}

/// 一次完整解析的结果；`body` 不含 frontmatter。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedSkill {
    pub name: String,
    pub description: String,
    pub body: String,
}

/// frontmatter 解析错误；字段名稳定，便于 issue 文本。
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SkillParseError {
    #[error("missing YAML frontmatter delimited by ---")]
    MissingFrontmatter,
    #[error("unterminated YAML frontmatter")]
    UnterminatedFrontmatter,
    #[error("invalid YAML frontmatter: {0}")]
    InvalidYaml(String),
    #[error("missing field `{0}`")]
    MissingField(&'static str),
    #[error("invalid {field}: {reason}")]
    InvalidField { field: &'static str, reason: String },
}

/// 解析 `SKILL.md`；`fallback_name` 通常是目录名。
pub fn parse_skill(contents: &str, fallback_name: &str) -> Result<ParsedSkill, SkillParseError> {
    let contents = contents.strip_prefix('\u{feff}').unwrap_or(contents);
    // 统一换行，保证 CRLF 文件的 frontmatter 边界可识别。
    let normalized = contents.replace("\r\n", "\n").replace('\r', "\n");
    let lines = normalized.split('\n').collect::<Vec<_>>();

    if lines.first().map(|line| line.trim()) != Some("---") {
        return Err(SkillParseError::MissingFrontmatter);
    }
    let end = lines
        .iter()
        .enumerate()
        .skip(1)
        .find(|(_, line)| matches!(line.trim(), "---" | "..."))
        .map(|(index, _)| index)
        .ok_or(SkillParseError::UnterminatedFrontmatter)?;

    let frontmatter = lines[1..end].join("\n");
    let fields: Frontmatter = serde_yaml::from_str(&frontmatter)
        .map_err(|error| SkillParseError::InvalidYaml(error.to_string()))?;
    let name = fields
        .name
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| fallback_name.trim().to_owned());
    validate_name(&name)?;

    let description = fields.description.unwrap_or_default();
    let description = description.split_whitespace().collect::<Vec<_>>().join(" ");
    if description.is_empty() {
        return Err(SkillParseError::MissingField("description"));
    }

    Ok(ParsedSkill {
        name,
        description,
        body: lines[end + 1..].join("\n").trim().to_owned(),
    })
}

/// 只取顶层 name/description；嵌套 `metadata` 等字段由 serde 忽略。
#[derive(Debug, Default, Deserialize)]
struct Frontmatter {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    description: Option<String>,
}

fn validate_name(name: &str) -> Result<(), SkillParseError> {
    if name.is_empty() {
        return Err(SkillParseError::MissingField("name"));
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(invalid(
            "name",
            format!("must be at most {MAX_NAME_CHARS} characters"),
        ));
    }
    if !name
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '-'))
    {
        return Err(invalid("name", "must match [A-Za-z0-9_-]"));
    }
    Ok(())
}

fn invalid(field: &'static str, reason: impl Into<String>) -> SkillParseError {
    SkillParseError::InvalidField {
        field,
        reason: reason.into(),
    }
}

#[cfg(test)]
#[path = "metadata_test.rs"]
mod tests;
