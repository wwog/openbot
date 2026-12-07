//! SKILL.md frontmatter 解析与元数据校验。
//! 只解析 `name`/`description`（含引号与简单块标量），不引入 YAML 依赖。
//! 解析失败返回结构化错误；调用方决定跳过并记录 issue，不中断整个索引。

use std::path::PathBuf;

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

    let fields = parse_fields(&lines[1..end])?;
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

#[derive(Default)]
struct Fields {
    name: Option<String>,
    description: Option<String>,
}

fn parse_fields(lines: &[&str]) -> Result<Fields, SkillParseError> {
    let mut fields = Fields::default();
    let mut index = 0;
    while index < lines.len() {
        let line = lines[index];
        let trimmed = line.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            index += 1;
            continue;
        }
        // 嵌套 metadata 由 indentation 标识，v1 不消费。
        if trimmed.len() != line.len() {
            index += 1;
            continue;
        }
        let Some((key, rest)) = trimmed.split_once(':') else {
            index += 1;
            continue;
        };
        let key = key.trim();
        let field = match key {
            "name" => "name",
            "description" => "description",
            _ => {
                index += 1;
                continue;
            }
        };
        let (value, consumed) = parse_scalar(rest.trim_start(), &lines[index + 1..], field)?;
        match field {
            "name" => fields.name = Some(value),
            "description" => fields.description = Some(value),
            _ => {}
        }
        index += 1 + consumed;
    }
    Ok(fields)
}

/// 返回 (值, 消费的后续行数)。只支持单行/引号/`|`/`>`，覆盖 SKILL.md 常见写法。
fn parse_scalar(
    raw: &str,
    following: &[&str],
    field: &'static str,
) -> Result<(String, usize), SkillParseError> {
    let raw = raw.trim_end();
    if raw.starts_with('|') || raw.starts_with('>') {
        let folded = raw.starts_with('>');
        let mut collected = Vec::new();
        for line in following {
            if line.trim().is_empty() {
                collected.push("");
                continue;
            }
            let indent = line.len() - line.trim_start().len();
            if indent == 0 {
                break;
            }
            collected.push(*line);
        }
        let min_indent = collected
            .iter()
            .filter(|line| !line.trim().is_empty())
            .map(|line| line.len() - line.trim_start().len())
            .min()
            .unwrap_or(0);
        let parts = collected
            .iter()
            .map(|line| {
                if line.trim().is_empty() {
                    String::new()
                } else {
                    line.chars()
                        .skip(min_indent)
                        .collect::<String>()
                        .trim_end()
                        .to_owned()
                }
            })
            .collect::<Vec<_>>();
        let mut value = if folded {
            let mut folded_text = String::new();
            for part in parts {
                if part.is_empty() {
                    folded_text.push('\n');
                } else {
                    if !folded_text.is_empty() && !folded_text.ends_with('\n') {
                        folded_text.push(' ');
                    }
                    folded_text.push_str(&part);
                }
            }
            folded_text
        } else {
            parts.join("\n")
        };
        value = value.trim().to_owned();
        return Ok((value, collected.len()));
    }
    if let Some(rest) = raw.strip_prefix('"') {
        return parse_double_quoted(rest, field).map(|value| (value, 0));
    }
    if let Some(rest) = raw.strip_prefix('\'') {
        return parse_single_quoted(rest, field).map(|value| (value, 0));
    }
    Ok((strip_inline_comment(raw).trim().to_owned(), 0))
}

fn parse_double_quoted(raw: &str, field: &'static str) -> Result<String, SkillParseError> {
    let mut value = String::new();
    let mut escaped = false;
    for character in raw.chars() {
        if escaped {
            value.push(match character {
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                '"' => '"',
                '\\' => '\\',
                other => other,
            });
            escaped = false;
            continue;
        }
        match character {
            '\\' => escaped = true,
            '"' => return Ok(value),
            other => value.push(other),
        }
    }
    Err(invalid(field, "unterminated double-quoted string"))
}

fn parse_single_quoted(raw: &str, field: &'static str) -> Result<String, SkillParseError> {
    let mut value = String::new();
    let mut chars = raw.chars().peekable();
    while let Some(character) = chars.next() {
        if character == '\'' {
            if chars.peek() == Some(&'\'') {
                chars.next();
                value.push('\'');
                continue;
            }
            return Ok(value);
        }
        value.push(character);
    }
    Err(invalid(field, "unterminated single-quoted string"))
}

fn strip_inline_comment(raw: &str) -> &str {
    let bytes = raw.as_bytes();
    for (index, byte) in bytes.iter().enumerate() {
        if *byte == b'#' && (index == 0 || bytes[index - 1].is_ascii_whitespace()) {
            return &raw[..index];
        }
    }
    raw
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
