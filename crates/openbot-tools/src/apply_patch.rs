//! apply_patch 工具：解析 codex patch 语法后在 workspace 内落盘。
//! 先规划所有改动（读取/校验/匹配），再执行写入，避免坏 hunk 写一半。
//! 只做工作区边界检查；symlink 逃逸由后续 sandbox/runtime 处理。

use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use async_trait::async_trait;
use openbot_core::RiskLevel;
use serde_json::{Value, json};

use crate::patch_parser::{Hunk, UpdateChunk, parse_patch};
use crate::tool::{Tool, ToolContext, ToolError, ToolOutput};

/// apply_patch 工具。
pub struct ApplyPatchTool {
    timeout: Duration,
}

impl Default for ApplyPatchTool {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(30),
        }
    }
}

impl ApplyPatchTool {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait]
impl Tool for ApplyPatchTool {
    fn name(&self) -> &str {
        "apply_patch"
    }

    fn description(&self) -> &str {
        "Apply a codex-style patch (*** Begin Patch ... *** End Patch) to files in the workspace."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "patch": { "type": "string", "description": "Patch text using the codex apply_patch grammar" }
            },
            "required": ["patch"],
            "additionalProperties": false
        })
    }

    fn risk(&self, _args: &Value) -> RiskLevel {
        RiskLevel::High
    }

    fn timeout(&self) -> Duration {
        self.timeout
    }

    async fn execute(&self, ctx: ToolContext, args: Value) -> Result<ToolOutput, ToolError> {
        let patch = args
            .get("patch")
            .and_then(Value::as_str)
            .ok_or_else(|| ToolError::InvalidArgs("patch is required".into()))?;
        let hunks =
            parse_patch(patch).map_err(|error| ToolError::InvalidArgs(error.to_string()))?;
        let planned = plan_changes(&ctx.cwd, hunks).await?;
        let summary = apply_changes(planned).await?;
        Ok(ToolOutput::text(summary))
    }
}

#[derive(Debug)]
enum PlannedChange {
    Add {
        path: PathBuf,
        contents: String,
    },
    Delete {
        path: PathBuf,
    },
    Update {
        path: PathBuf,
        contents: String,
        move_to: Option<PathBuf>,
    },
}

async fn plan_changes(cwd: &Path, hunks: Vec<Hunk>) -> Result<Vec<PlannedChange>, ToolError> {
    let mut planned = Vec::with_capacity(hunks.len());
    let mut seen = HashSet::new();
    for hunk in hunks {
        match hunk {
            Hunk::AddFile { path, contents } => {
                let path = safe_path(cwd, &path)?;
                ensure_unique(&mut seen, &path)?;
                if tokio::fs::try_exists(&path).await.map_err(io_error)? {
                    return Err(ToolError::InvalidArgs(format!(
                        "add file failed: {} already exists",
                        display_relative(cwd, &path)
                    )));
                }
                planned.push(PlannedChange::Add { path, contents });
            }
            Hunk::DeleteFile { path } => {
                let path = safe_path(cwd, &path)?;
                ensure_unique(&mut seen, &path)?;
                if !tokio::fs::try_exists(&path).await.map_err(io_error)? {
                    return Err(ToolError::InvalidArgs(format!(
                        "delete file failed: {} does not exist",
                        display_relative(cwd, &path)
                    )));
                }
                planned.push(PlannedChange::Delete { path });
            }
            Hunk::UpdateFile {
                path,
                move_to,
                chunks,
            } => {
                let path = safe_path(cwd, &path)?;
                ensure_unique(&mut seen, &path)?;
                let original = tokio::fs::read_to_string(&path).await.map_err(|error| {
                    ToolError::InvalidArgs(format!(
                        "update file failed: cannot read {}: {error}",
                        display_relative(cwd, &path)
                    ))
                })?;
                let contents = apply_chunks(&original, &chunks).map_err(|message| {
                    ToolError::InvalidArgs(format!(
                        "update file failed for {}: {message}",
                        display_relative(cwd, &path)
                    ))
                })?;
                let move_to = if let Some(target) = move_to {
                    let target = safe_path(cwd, &target)?;
                    ensure_unique(&mut seen, &target)?;
                    if target != path && tokio::fs::try_exists(&target).await.map_err(io_error)? {
                        return Err(ToolError::InvalidArgs(format!(
                            "move target {} already exists",
                            display_relative(cwd, &target)
                        )));
                    }
                    Some(target)
                } else {
                    None
                };
                planned.push(PlannedChange::Update {
                    path,
                    contents,
                    move_to,
                });
            }
        }
    }
    Ok(planned)
}

async fn apply_changes(planned: Vec<PlannedChange>) -> Result<String, ToolError> {
    let mut added = 0;
    let mut updated = 0;
    let mut deleted = 0;
    for change in planned {
        match change {
            PlannedChange::Add { path, contents } => {
                if let Some(parent) = path.parent() {
                    tokio::fs::create_dir_all(parent).await.map_err(io_error)?;
                }
                tokio::fs::write(&path, contents).await.map_err(io_error)?;
                added += 1;
            }
            PlannedChange::Delete { path } => {
                tokio::fs::remove_file(&path).await.map_err(io_error)?;
                deleted += 1;
            }
            PlannedChange::Update {
                path,
                contents,
                move_to,
            } => {
                if let Some(target) = move_to {
                    if let Some(parent) = target.parent() {
                        tokio::fs::create_dir_all(parent).await.map_err(io_error)?;
                    }
                    tokio::fs::write(&target, contents)
                        .await
                        .map_err(io_error)?;
                    tokio::fs::remove_file(&path).await.map_err(io_error)?;
                } else {
                    tokio::fs::write(&path, contents).await.map_err(io_error)?;
                }
                updated += 1;
            }
        }
    }
    Ok(format!(
        "Applied patch: {added} added, {updated} updated, {deleted} deleted"
    ))
}

fn ensure_unique(seen: &mut HashSet<PathBuf>, path: &Path) -> Result<(), ToolError> {
    if !seen.insert(path.to_path_buf()) {
        return Err(ToolError::InvalidArgs(format!(
            "patch touches the same path more than once: {}",
            path.display()
        )));
    }
    Ok(())
}

fn safe_path(cwd: &Path, path: &Path) -> Result<PathBuf, ToolError> {
    if path.as_os_str().is_empty() || path.is_absolute() {
        return Err(ToolError::InvalidArgs(format!(
            "patch path must be relative: {}",
            path.display()
        )));
    }
    if path.components().any(|component| {
        matches!(
            component,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        )
    }) {
        return Err(ToolError::InvalidArgs(format!(
            "patch path escapes the workspace: {}",
            path.display()
        )));
    }
    Ok(cwd.join(path))
}

fn display_relative(cwd: &Path, path: &Path) -> String {
    path.strip_prefix(cwd).unwrap_or(path).display().to_string()
}

fn io_error(error: std::io::Error) -> ToolError {
    ToolError::Internal(error.to_string())
}

/// 应用 update chunks；保留原文件的行尾（LF/CRLF）与结尾换行习惯。
fn apply_chunks(original: &str, chunks: &[UpdateChunk]) -> Result<String, String> {
    let line_ending = if original.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let normalized = original.replace("\r\n", "\n");
    let had_trailing_newline = normalized.ends_with('\n');
    let mut lines = normalized
        .split('\n')
        .map(str::to_owned)
        .collect::<Vec<_>>();
    if had_trailing_newline {
        lines.pop();
    }
    if normalized.is_empty() {
        lines.clear();
    }

    let mut cursor = 0;
    for (index, chunk) in chunks.iter().enumerate() {
        let position = if chunk.old_lines.is_empty() {
            if let Some(context) = &chunk.context {
                lines
                    .iter()
                    .enumerate()
                    .skip(cursor)
                    .find(|(_, line)| *line == context)
                    .map(|(position, _)| position + 1)
                    .ok_or_else(|| {
                        format!("chunk {} context `{context}` was not found", index + 1)
                    })?
            } else {
                cursor.min(lines.len())
            }
        } else {
            find_sequence(&lines, &chunk.old_lines, cursor).ok_or_else(|| {
                let context = chunk
                    .context
                    .as_deref()
                    .map(|context| format!(" (context `{context}`)"))
                    .unwrap_or_default();
                format!(
                    "chunk {} did not match at or after line {}{}",
                    index + 1,
                    cursor + 1,
                    context
                )
            })?
        };
        if chunk.end_of_file && position + chunk.old_lines.len() != lines.len() {
            return Err(format!(
                "chunk {} is marked end-of-file but matching lines are not at the end",
                index + 1
            ));
        }
        lines.splice(
            position..position + chunk.old_lines.len(),
            chunk.new_lines.iter().cloned(),
        );
        cursor = position + chunk.new_lines.len();
    }

    let mut result = lines.join(line_ending);
    if had_trailing_newline || (original.is_empty() && !lines.is_empty()) {
        result.push_str(line_ending);
    }
    Ok(result)
}

fn find_sequence(lines: &[String], needle: &[String], from: usize) -> Option<usize> {
    if needle.is_empty() {
        return Some(from.min(lines.len()));
    }
    if needle.len() > lines.len() {
        return None;
    }
    (from..=lines.len() - needle.len())
        .find(|&position| &lines[position..position + needle.len()] == needle)
}

#[cfg(test)]
#[path = "apply_patch_test.rs"]
mod tests;
