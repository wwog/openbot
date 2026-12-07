//! apply_patch 工具：解析 codex patch 语法后在 workspace 内落盘。
//! 与 codex 一致：按 hunk 顺序应用，失败不会回滚已完成的前序 hunk。
//! 只做工作区边界检查；symlink 逃逸由 sandbox/runtime 处理。

use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use async_trait::async_trait;
use openbot_core::RiskLevel;
use openbot_model::ToolDefinition;
use serde_json::{Value, json};

use crate::patch_parser::{Hunk, UpdateChunk, parse_patch};
use crate::seek_sequence;
use crate::text_file::{Replacement, SourceFile};
use crate::tool::{Tool, ToolContext, ToolError, ToolOutput};

/// codex 的 apply_patch 是 FREEFORM 工具；这里保存 Lark 语法供支持 custom tool 的 provider 使用。
pub const APPLY_PATCH_LARK_GRAMMAR: &str = r#"start: begin_patch hunk+ end_patch
begin_patch: "*** Begin Patch" LF
end_patch: "*** End Patch" LF?
hunk: add_hunk | delete_hunk | update_hunk
add_hunk: "*** Add File: " filename LF add_line+
delete_hunk: "*** Delete File: " filename LF
update_hunk: "*** Update File: " filename LF change_move? change?
filename: /(.+)/
add_line: "+" /(.*)/ LF -> line
change_move: "*** Move to: " filename LF
change: (change_context | change_line)+ eof_line?
change_context: ("@@" | "@@ " /(.+)/) LF
change_line: ("+" | "-" | " ") /(.*)/ LF
eof_line: "*** End of File" LF
%import common.LF"#;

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
        "The `apply_patch` tool can be used to edit files. This is a FREEFORM tool, so do not wrap the patch in JSON."
    }

    fn parameters(&self) -> Value {
        // provider 不支持 freeform 时，adapter 会降级成这个 JSON 形状。
        json!({
            "type": "object",
            "properties": {
                "input": {
                    "type": "string",
                    "description": "Raw patch text using the *** Begin Patch ... *** End Patch grammar."
                }
            },
            "required": ["input"],
            "additionalProperties": false
        })
    }

    fn definition(&self) -> ToolDefinition {
        ToolDefinition::Freeform {
            name: self.name().to_owned(),
            description: Some(self.description().to_owned()),
            format: APPLY_PATCH_LARK_GRAMMAR.to_owned(),
        }
    }

    fn risk(&self, _args: &Value) -> RiskLevel {
        RiskLevel::High
    }

    fn timeout(&self) -> Duration {
        self.timeout
    }

    async fn execute(&self, ctx: ToolContext, args: Value) -> Result<ToolOutput, ToolError> {
        if ctx.security.sandbox == openbot_core::SandboxMode::ReadOnly {
            return Err(ToolError::InvalidArgs(
                "apply_patch is disabled by sandbox mode `read-only`".into(),
            ));
        }
        let patch = patch_argument(&args)?;
        let hunks =
            parse_patch(patch).map_err(|error| ToolError::InvalidArgs(error.to_string()))?;
        apply_hunks(&ctx.cwd, &ctx.security, hunks).await
    }
}

/// 同时接受 freeform 原始文本、`{"input": ...}` 和旧的 `{"patch": ...}`。
fn patch_argument(args: &Value) -> Result<&str, ToolError> {
    if let Some(text) = args.as_str() {
        return Ok(text);
    }
    args.get("input")
        .or_else(|| args.get("patch"))
        .and_then(Value::as_str)
        .ok_or_else(|| ToolError::InvalidArgs("patch input is required".into()))
}

/// 按 hunk 顺序应用；与 codex 一样不做事务回滚。
async fn apply_hunks(
    cwd: &Path,
    security: &openbot_core::SecurityProfile,
    hunks: Vec<Hunk>,
) -> Result<ToolOutput, ToolError> {
    let mut summary = Vec::new();
    for hunk in hunks {
        match hunk {
            Hunk::AddFile { path, contents } => {
                let display = path.clone();
                let path = safe_path(cwd, security, &path).await?;
                crate::patch_io::write(&path, contents.as_bytes(), true).map_err(io_error)?;
                summary.push(format!("A {}", display.display()));
            }
            Hunk::DeleteFile { path } => {
                let display = path.clone();
                let path = safe_path(cwd, security, &path).await?;
                crate::patch_io::remove_file(&path).map_err(io_error)?;
                summary.push(format!("D {}", display.display()));
            }
            Hunk::UpdateFile {
                path,
                move_to,
                chunks,
            } => {
                let display = path.clone();
                let path = safe_path(cwd, security, &path).await?;
                let original = crate::patch_io::read_to_string(&path).map_err(|error| {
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
                if let Some(target) = move_to {
                    let target_display = target.clone();
                    let target = safe_path(cwd, security, &target).await?;
                    crate::patch_io::write(&target, contents.as_bytes(), true).map_err(io_error)?;
                    crate::patch_io::remove_file(&path).map_err(io_error)?;
                    summary.push(format!("M {}", target_display.display()));
                } else {
                    crate::patch_io::write(&path, contents.as_bytes(), false).map_err(io_error)?;
                    summary.push(format!("M {}", display.display()));
                }
            }
        }
    }
    Ok(ToolOutput::text(format!(
        "Success. Updated the following files:\n{}\n",
        summary.join("\n")
    )))
}

async fn safe_path(
    cwd: &Path,
    security: &openbot_core::SecurityProfile,
    path: &Path,
) -> Result<PathBuf, ToolError> {
    if path.as_os_str().is_empty() {
        return Err(ToolError::InvalidArgs("patch path is empty".into()));
    }
    if !path.is_absolute()
        && path.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err(ToolError::InvalidArgs(format!(
            "patch path escapes the workspace: {}",
            path.display()
        )));
    }
    let candidate = if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd.join(path)
    };
    // 允许写尚未创建的文件，但已有的路径分量（含 symlink 目标）必须落在允许根内。
    let resolved = resolve_existing_or_parent(&candidate, path).await?;
    let mut roots =
        vec![tokio::fs::canonicalize(cwd).await.map_err(|error| {
            ToolError::InvalidArgs(format!("workspace is not readable: {error}"))
        })?];
    for root in security.explicit_writable_roots() {
        if let Ok(root) = tokio::fs::canonicalize(root).await {
            roots.push(root);
        }
    }
    if roots.iter().any(|root| resolved.starts_with(root)) {
        Ok(resolved)
    } else {
        Err(ToolError::InvalidArgs(format!(
            "patch path must be inside the workspace or writable_roots: {}",
            path.display()
        )))
    }
}

/// 规范化最近的已存在祖先，再把尚未创建的后缀拼回去。
async fn resolve_existing_or_parent(
    candidate: &Path,
    display: &Path,
) -> Result<PathBuf, ToolError> {
    let mut ancestor = candidate;
    let mut tail = Vec::new();
    loop {
        if tokio::fs::symlink_metadata(ancestor).await.is_ok() {
            break;
        }
        let Some(name) = ancestor.file_name() else {
            return Err(ToolError::InvalidArgs(format!(
                "patch path escapes the workspace: {}",
                display.display()
            )));
        };
        tail.push(name.to_owned());
        ancestor = ancestor.parent().ok_or_else(|| {
            ToolError::InvalidArgs(format!(
                "patch path escapes the workspace: {}",
                display.display()
            ))
        })?;
    }
    let mut resolved = tokio::fs::canonicalize(ancestor)
        .await
        .map_err(|error| ToolError::InvalidArgs(error.to_string()))?;
    for component in tail.iter().rev() {
        resolved.push(component);
    }
    Ok(resolved)
}

fn display_relative(cwd: &Path, path: &Path) -> String {
    path.strip_prefix(cwd).unwrap_or(path).display().to_string()
}

fn io_error(error: std::io::Error) -> ToolError {
    ToolError::Internal(error.to_string())
}

/// 应用 update chunks；保留每行原始行尾（LF/CRLF/CR）与结尾换行习惯。
/// 匹配算法逐字移植自 codex-rs/apply-patch（seek_sequence + text_file）。
fn apply_chunks(original: &str, chunks: &[UpdateChunk]) -> Result<String, String> {
    let mut source_file = SourceFile::parse(original);
    let original_lines = source_file.line_texts();
    let replacements = compute_replacements(&original_lines, chunks)?;
    source_file.apply_replacements(&replacements);
    Ok(source_file.into_contents())
}

/// 计算 `(start_index, old_len, new_lines)`；上下文行保留原文件内容与行尾。
fn compute_replacements(
    original_lines: &[String],
    chunks: &[UpdateChunk],
) -> Result<Vec<Replacement>, String> {
    let mut replacements = Vec::new();
    let mut line_index = 0;

    for (index, chunk) in chunks.iter().enumerate() {
        if let Some(context_line) = &chunk.context {
            let Some(found) = seek_sequence::seek_sequence(
                original_lines,
                std::slice::from_ref(context_line),
                line_index,
                false,
            ) else {
                return Err(format!(
                    "chunk {} context `{context_line}` was not found",
                    index + 1
                ));
            };
            line_index = found + 1;
        }

        if chunk.old_lines.is_empty() {
            replacements.push((original_lines.len(), 0, chunk.new_lines.clone()));
            continue;
        }

        // 末尾空行表示文件最后的换行；SourceFile 把它挂在前一行上，直接搜会落空。
        let mut pattern: &[String] = &chunk.old_lines;
        let mut new_slice: &[String] = &chunk.new_lines;
        let mut found =
            seek_sequence::seek_sequence(original_lines, pattern, line_index, chunk.end_of_file);
        if found.is_none() && pattern.last().is_some_and(String::is_empty) {
            pattern = &pattern[..pattern.len() - 1];
            if new_slice.last().is_some_and(String::is_empty) {
                new_slice = &new_slice[..new_slice.len() - 1];
            }
            found = seek_sequence::seek_sequence(
                original_lines,
                pattern,
                line_index,
                chunk.end_of_file,
            );
        }

        let Some(start_idx) = found else {
            return Err(format!(
                "chunk {} did not match at or after line {}:\n{}",
                index + 1,
                line_index + 1,
                chunk.old_lines.join("\n")
            ));
        };

        // 上下文行在 old/new 两侧都存在；保留原行，避免混合行尾被统一改写。
        let mut old_start = 0;
        let mut new_start = 0;
        for &(old_context, new_context) in &chunk.context_line_indices {
            if old_context >= pattern.len() || new_context >= new_slice.len() {
                break;
            }
            if old_start != old_context || new_start != new_context {
                replacements.push((
                    start_idx + old_start,
                    old_context - old_start,
                    new_slice[new_start..new_context].to_vec(),
                ));
            }
            old_start = old_context + 1;
            new_start = new_context + 1;
        }
        if old_start != pattern.len() || new_start != new_slice.len() {
            replacements.push((
                start_idx + old_start,
                pattern.len() - old_start,
                new_slice[new_start..].to_vec(),
            ));
        }
        line_index = start_idx + pattern.len();
    }

    replacements.sort_by_key(|(index, _, _)| *index);
    Ok(replacements)
}

#[cfg(test)]
#[path = "apply_patch_test.rs"]
mod tests;
