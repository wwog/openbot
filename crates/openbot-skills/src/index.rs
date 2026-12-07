//! SKILL.md 目录索引：扫描、元数据 prompt 片段与正文按需加载。
//! 负责确定性排序、重复/损坏 skill 的显式 issue；不把正文放进索引。
//! 正文每次按需从磁盘读取并校验名称，文件变化时返回结构化错误。

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::metadata::{SkillMetadata, parse_skill};

/// 单次扫描的 skill 上限，防止恶意目录无限膨胀。
pub const MAX_SKILLS: usize = 256;
/// 单个 SKILL.md 上限；超限记录 issue，不读取正文。
pub const MAX_SKILL_FILE_BYTES: u64 = 1024 * 1024;
/// prompt 中 skills index 的默认字符预算。
pub const DEFAULT_INDEX_BUDGET_CHARS: usize = 4096;
/// 单条 description 在 index 中的最大字符数。
pub const MAX_INDEX_DESCRIPTION_CHARS: usize = 320;

/// 扫描/解析失败项；索引仍然可用，但调用方必须能看见缺口。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkillIssue {
    pub path: PathBuf,
    pub message: String,
}

/// 不可变 skill 索引；只含元数据，不持有正文。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SkillIndex {
    skills: Vec<SkillMetadata>,
    issues: Vec<SkillIssue>,
}

/// 按需加载的正文；`body` 不含 frontmatter。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkillBody {
    pub name: String,
    pub body: String,
    pub path: PathBuf,
}

/// 正文加载错误；Unknown 是模型可见错误，其余是宿主/文件系统错误。
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SkillLoadError {
    #[error("unknown skill `{name}`")]
    UnknownSkill { name: String },
    #[error("failed to read skill `{name}` at {path}: {message}")]
    Read {
        name: String,
        path: PathBuf,
        message: String,
    },
    #[error("skill `{name}` exceeds the {limit} byte limit")]
    TooLarge { name: String, limit: u64 },
    #[error("skill `{name}` changed on disk: expected name `{expected}`, found `{actual}`")]
    Changed {
        name: String,
        expected: String,
        actual: String,
    },
    #[error("skill `{name}` is invalid: {message}")]
    Invalid { name: String, message: String },
}

impl SkillIndex {
    /// 扫描一个 root；不存在的 root 视为没有 skills。
    #[must_use]
    pub fn load(root: impl Into<PathBuf>) -> Self {
        Self::load_roots(&[root.into()])
    }

    /// 按 root 顺序扫描；同名 skill 保留先出现的，后续记录 issue。
    #[must_use]
    pub fn load_roots(roots: &[PathBuf]) -> Self {
        let mut skills: Vec<SkillMetadata> = Vec::new();
        let mut issues = Vec::new();
        let mut seen = HashSet::new();

        'roots: for root in roots {
            if !root.exists() {
                continue;
            }
            if !root.is_dir() {
                issues.push(SkillIssue {
                    path: root.clone(),
                    message: "skill root is not a directory".to_owned(),
                });
                continue;
            }
            for (path, fallback_name) in skill_candidates(root, &mut issues) {
                if skills.len() >= MAX_SKILLS {
                    issues.push(SkillIssue {
                        path: root.clone(),
                        message: format!(
                            "skill limit of {MAX_SKILLS} reached; remaining skills skipped"
                        ),
                    });
                    break 'roots;
                }
                match load_metadata(&path, &fallback_name) {
                    Ok(metadata) => {
                        if !seen.insert(metadata.name.clone()) {
                            issues.push(SkillIssue {
                                path,
                                message: format!(
                                    "duplicate skill name `{}`; the earlier skill was kept",
                                    metadata.name
                                ),
                            });
                            continue;
                        }
                        skills.push(metadata);
                    }
                    Err(message) => issues.push(SkillIssue { path, message }),
                }
            }
        }

        skills.sort_by(|left, right| left.name.cmp(&right.name));
        Self { skills, issues }
    }

    #[must_use]
    pub fn skills(&self) -> &[SkillMetadata] {
        &self.skills
    }

    #[must_use]
    pub fn issues(&self) -> &[SkillIssue] {
        &self.issues
    }

    #[must_use]
    pub fn get(&self, name: &str) -> Option<&SkillMetadata> {
        self.skills.iter().find(|skill| skill.name == name)
    }

    /// 按 AgentSpec.skills.allow 过滤；空 allow 表示全部保留。
    #[must_use]
    pub fn with_allowlist(mut self, allow: &[String]) -> Self {
        if allow.is_empty() {
            return self;
        }
        let allowed = allow.iter().map(String::as_str).collect::<HashSet<_>>();
        self.skills
            .retain(|skill| allowed.contains(skill.name.as_str()));
        self
    }

    #[must_use]
    pub fn names(&self) -> Vec<&str> {
        self.skills
            .iter()
            .map(|skill| skill.name.as_str())
            .collect()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.skills.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.skills.is_empty()
    }

    /// 渲染进 system prompt 的元数据片段；正文绝不进入这里。
    #[must_use]
    pub fn render_index(&self, max_chars: usize) -> String {
        if self.skills.is_empty() || max_chars == 0 {
            return String::new();
        }
        let mut output = format!(
            "Available skills. Call `{}` with the skill name to load its full instructions:\n",
            crate::LOAD_SKILL_TOOL_NAME
        );
        if char_count(&output) > max_chars {
            return String::new();
        }

        let mut included = 0;
        for skill in &self.skills {
            let description = truncate_chars(&skill.description, MAX_INDEX_DESCRIPTION_CHARS);
            let entry = format!("- {}: {description}\n", skill.name);
            if char_count(&output) + char_count(&entry) > max_chars {
                break;
            }
            output.push_str(&entry);
            included += 1;
        }
        if included == 0 {
            return String::new();
        }
        if included < self.skills.len() {
            let omitted = self.skills.len() - included;
            let marker = format!("- ... {omitted} more skill(s) omitted by prompt budget\n");
            if char_count(&output) + char_count(&marker) <= max_chars {
                output.push_str(&marker);
            }
        }
        output
    }

    /// 默认预算的 prompt 片段。
    #[must_use]
    pub fn render_prompt(&self) -> String {
        self.render_index(DEFAULT_INDEX_BUDGET_CHARS)
    }

    /// 按需加载正文；重新读取并验证 frontmatter 名称，避免返回过期 skill。
    pub fn load_body(&self, name: &str) -> Result<SkillBody, SkillLoadError> {
        let metadata = self.get(name).ok_or_else(|| SkillLoadError::UnknownSkill {
            name: name.to_owned(),
        })?;
        let path = metadata.path.clone();
        let size = fs::metadata(&path)
            .map_err(|error| SkillLoadError::Read {
                name: metadata.name.clone(),
                path: path.clone(),
                message: error.to_string(),
            })?
            .len();
        if size > MAX_SKILL_FILE_BYTES {
            return Err(SkillLoadError::TooLarge {
                name: metadata.name.clone(),
                limit: MAX_SKILL_FILE_BYTES,
            });
        }
        let contents = fs::read_to_string(&path).map_err(|error| SkillLoadError::Read {
            name: metadata.name.clone(),
            path: path.clone(),
            message: error.to_string(),
        })?;
        if u64::try_from(contents.len()).unwrap_or(u64::MAX) > MAX_SKILL_FILE_BYTES {
            return Err(SkillLoadError::TooLarge {
                name: metadata.name.clone(),
                limit: MAX_SKILL_FILE_BYTES,
            });
        }
        let parsed =
            parse_skill(&contents, &metadata.name).map_err(|error| SkillLoadError::Invalid {
                name: metadata.name.clone(),
                message: error.to_string(),
            })?;
        if parsed.name != metadata.name {
            return Err(SkillLoadError::Changed {
                name: metadata.name.clone(),
                expected: metadata.name.clone(),
                actual: parsed.name,
            });
        }
        Ok(SkillBody {
            name: metadata.name.clone(),
            body: parsed.body,
            path,
        })
    }
}

fn skill_candidates(root: &Path, issues: &mut Vec<SkillIssue>) -> Vec<(PathBuf, String)> {
    let direct = root.join("SKILL.md");
    if direct.is_file() {
        return vec![(direct, fallback_name(root))];
    }

    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) => {
            issues.push(SkillIssue {
                path: root.to_owned(),
                message: format!("failed to read skill root: {error}"),
            });
            return Vec::new();
        }
    };

    let mut directories = Vec::new();
    for entry in entries {
        match entry {
            Ok(entry) if entry.path().is_dir() => directories.push(entry.path()),
            Ok(_) => {}
            Err(error) => issues.push(SkillIssue {
                path: root.to_owned(),
                message: format!("failed to read skill root entry: {error}"),
            }),
        }
    }
    directories.sort();

    directories
        .into_iter()
        .filter_map(|directory| {
            let path = directory.join("SKILL.md");
            path.is_file().then(|| (path, fallback_name(&directory)))
        })
        .collect()
}

fn fallback_name(path: &Path) -> String {
    path.file_name()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or("skill")
        .to_owned()
}

fn load_metadata(path: &Path, fallback_name: &str) -> Result<SkillMetadata, String> {
    let size = fs::metadata(path)
        .map_err(|error| format!("failed to stat SKILL.md: {error}"))?
        .len();
    if size > MAX_SKILL_FILE_BYTES {
        return Err(format!(
            "SKILL.md exceeds {MAX_SKILL_FILE_BYTES} bytes ({size} bytes)"
        ));
    }
    let contents =
        fs::read_to_string(path).map_err(|error| format!("failed to read SKILL.md: {error}"))?;
    if u64::try_from(contents.len()).unwrap_or(u64::MAX) > MAX_SKILL_FILE_BYTES {
        return Err(format!(
            "SKILL.md exceeds {MAX_SKILL_FILE_BYTES} bytes ({size} bytes before read)"
        ));
    }
    let parsed = parse_skill(&contents, fallback_name).map_err(|error| error.to_string())?;
    Ok(SkillMetadata {
        name: parsed.name,
        description: parsed.description,
        path: path.to_owned(),
    })
}

fn char_count(text: &str) -> usize {
    text.chars().count()
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    if char_count(text) <= max_chars {
        return text.to_owned();
    }
    let mut truncated = text
        .chars()
        .take(max_chars.saturating_sub(1))
        .collect::<String>();
    truncated.push('…');
    truncated
}

#[cfg(test)]
#[path = "index_test.rs"]
mod tests;
