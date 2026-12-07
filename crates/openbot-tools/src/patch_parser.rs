//! codex apply_patch 语法解析：Begin/End + Add/Delete/Update + Move/EOF。
//! 负责把文本变成结构化 hunk；不检查文件系统，也不执行写入。
//! 语法对齐 codex-rs/apply-patch 的 Lark 规则，错误信息带行号。

use std::path::PathBuf;

const BEGIN: &str = "*** Begin Patch";
const END: &str = "*** End Patch";
const ADD_FILE: &str = "*** Add File: ";
const DELETE_FILE: &str = "*** Delete File: ";
const UPDATE_FILE: &str = "*** Update File: ";
const MOVE_TO: &str = "*** Move to: ";
const EOF_MARKER: &str = "*** End of File";

/// 一个 patch 文件。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hunk {
    AddFile {
        path: PathBuf,
        contents: String,
    },
    DeleteFile {
        path: PathBuf,
    },
    UpdateFile {
        path: PathBuf,
        move_to: Option<PathBuf>,
        chunks: Vec<UpdateChunk>,
    },
}

/// 一段 update；old/new 已包含上下文行。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateChunk {
    pub context: Option<String>,
    pub old_lines: Vec<String>,
    pub new_lines: Vec<String>,
    /// 上下文行在 old/new 中的下标对；应用时保留原始行内容与行尾。
    pub context_line_indices: Vec<(usize, usize)>,
    pub end_of_file: bool,
}

/// 解析错误。
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ParseError {
    #[error("patch must start with `{BEGIN}`")]
    MissingBegin,
    #[error("patch must end with `{END}`")]
    MissingEnd,
    #[error("line {line}: {message}")]
    Invalid { line: usize, message: String },
    #[error("patch contains no hunks")]
    Empty,
}

/// 解析完整 patch 文本。
pub fn parse_patch(input: &str) -> Result<Vec<Hunk>, ParseError> {
    let lines = input
        .lines()
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect::<Vec<_>>();
    let mut cursor = 0;

    let first = lines.first().ok_or(ParseError::MissingBegin)?;
    if first.trim() != BEGIN {
        return Err(ParseError::MissingBegin);
    }
    cursor += 1;
    let mut hunks = Vec::new();
    let mut ended = false;

    while cursor < lines.len() {
        let line_number = cursor + 1;
        let line = lines[cursor];
        let trimmed = line.trim();
        if trimmed.is_empty() {
            cursor += 1;
            continue;
        }
        if trimmed == END {
            ended = true;
            break;
        }
        if let Some(path) = trimmed.strip_prefix(ADD_FILE) {
            let path = parse_path(path, line_number)?;
            cursor += 1;
            let mut contents = Vec::new();
            while cursor < lines.len()
                && lines[cursor].trim() != END
                && !is_marker(lines[cursor].trim())
            {
                let body = lines[cursor];
                if let Some(text) = body.strip_prefix('+') {
                    contents.push(text.to_owned());
                } else {
                    return Err(ParseError::Invalid {
                        line: cursor + 1,
                        message: "add file lines must start with `+`".to_owned(),
                    });
                }
                cursor += 1;
            }
            hunks.push(Hunk::AddFile {
                path,
                contents: join_lines(&contents),
            });
            continue;
        }
        if let Some(path) = trimmed.strip_prefix(DELETE_FILE) {
            hunks.push(Hunk::DeleteFile {
                path: parse_path(path, line_number)?,
            });
            cursor += 1;
            continue;
        }
        if let Some(path) = trimmed.strip_prefix(UPDATE_FILE) {
            let path = parse_path(path, line_number)?;
            cursor += 1;
            let mut move_to = None;
            if cursor < lines.len()
                && let Some(target) = lines[cursor].trim().strip_prefix(MOVE_TO)
            {
                move_to = Some(parse_path(target, cursor + 1)?);
                cursor += 1;
            }
            let (chunks, next) = parse_chunks(&lines, cursor)?;
            cursor = next;
            if chunks.is_empty() && move_to.is_none() {
                return Err(ParseError::Invalid {
                    line: line_number,
                    message: "update file has no chunks or move target".to_owned(),
                });
            }
            hunks.push(Hunk::UpdateFile {
                path,
                move_to,
                chunks,
            });
            continue;
        }
        return Err(ParseError::Invalid {
            line: line_number,
            message: format!("unexpected patch line: {line}"),
        });
    }

    if !ended {
        return Err(ParseError::MissingEnd);
    }
    if hunks.is_empty() {
        return Err(ParseError::Empty);
    }
    Ok(hunks)
}

fn parse_chunks(
    lines: &[&str],
    mut cursor: usize,
) -> Result<(Vec<UpdateChunk>, usize), ParseError> {
    let mut chunks = Vec::new();
    while cursor < lines.len() {
        let trimmed = lines[cursor].trim();
        if is_marker(trimmed) || trimmed == END {
            break;
        }
        let Some(context) = parse_context_marker(lines[cursor]) else {
            return Err(ParseError::Invalid {
                line: cursor + 1,
                message: "update chunk must start with `@@`".to_owned(),
            });
        };
        let chunk_start = cursor + 1;
        cursor += 1;
        let mut chunk = UpdateChunk {
            context,
            old_lines: Vec::new(),
            new_lines: Vec::new(),
            context_line_indices: Vec::new(),
            end_of_file: false,
        };
        while cursor < lines.len() {
            let line = lines[cursor];
            let trimmed = line.trim();
            if parse_context_marker(line).is_some() || is_marker(trimmed) || trimmed == END {
                break;
            }
            if trimmed == EOF_MARKER {
                chunk.end_of_file = true;
                cursor += 1;
                break;
            }
            let Some(marker) = line.chars().next() else {
                return Err(ParseError::Invalid {
                    line: cursor + 1,
                    message: "empty patch line".to_owned(),
                });
            };
            let body = line.get(marker.len_utf8()..).unwrap_or("").to_owned();
            match marker {
                ' ' => {
                    chunk
                        .context_line_indices
                        .push((chunk.old_lines.len(), chunk.new_lines.len()));
                    chunk.old_lines.push(body.clone());
                    chunk.new_lines.push(body);
                }
                '+' => chunk.new_lines.push(body),
                '-' => chunk.old_lines.push(body),
                _ => {
                    return Err(ParseError::Invalid {
                        line: cursor + 1,
                        message: "change lines must start with ` `, `+`, or `-`".to_owned(),
                    });
                }
            }
            cursor += 1;
        }
        if chunk.old_lines.is_empty() && chunk.new_lines.is_empty() {
            return Err(ParseError::Invalid {
                line: chunk_start,
                message: "empty update chunk".to_owned(),
            });
        }
        chunks.push(chunk);
    }
    Ok((chunks, cursor))
}

fn parse_context_marker(line: &str) -> Option<Option<String>> {
    let trimmed = line.trim_end();
    if trimmed == "@@" {
        return Some(None);
    }
    trimmed
        .strip_prefix("@@ ")
        .map(|context| Some(context.to_owned()))
}

fn parse_path(raw: &str, line: usize) -> Result<PathBuf, ParseError> {
    let path = raw.trim();
    if path.is_empty() {
        return Err(ParseError::Invalid {
            line,
            message: "file path is empty".to_owned(),
        });
    }
    Ok(PathBuf::from(path))
}

fn is_marker(line: &str) -> bool {
    line.starts_with(ADD_FILE)
        || line.starts_with(DELETE_FILE)
        || line.starts_with(UPDATE_FILE)
        || line.starts_with(MOVE_TO)
}

fn join_lines(lines: &[String]) -> String {
    let mut text = lines.join("\n");
    if !text.is_empty() {
        text.push('\n');
    }
    text
}

#[cfg(test)]
#[path = "patch_parser_test.rs"]
mod tests;
