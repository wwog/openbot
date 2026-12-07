//! view_image：把工作区内的本地图片读成模型可见的图片内容。
//! 只做路径边界、类型与大小检查；不理解图片语义，也不做缩放。
//! 与 codex 一样限制在 workspace/显式 readable roots 内。

use std::path::{Path, PathBuf};

use async_trait::async_trait;
use openbot_core::RiskLevel;
use openbot_model::{ContentPart, ImageContent, ImageSource};
use serde_json::{Value, json};

use crate::tool::{Tool, ToolContext, ToolError, ToolOutput};

const MAX_IMAGE_BYTES: u64 = 20 * 1024 * 1024;

/// view_image 工具。
pub struct ViewImageTool;

#[async_trait]
impl Tool for ViewImageTool {
    fn name(&self) -> &str {
        "view_image"
    }

    fn description(&self) -> &str {
        "View a local image file from the filesystem when visual inspection is needed. Use this for images already available on disk."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "Local filesystem path to an image file."
                },
                "detail": {
                    "type": "string",
                    "enum": ["high", "original"],
                    "description": "Image detail level. Defaults to `high`; use `original` to preserve exact resolution."
                }
            },
            "required": ["path"],
            "additionalProperties": false
        })
    }

    fn risk(&self, _args: &Value) -> RiskLevel {
        RiskLevel::Low
    }

    fn max_output_bytes(&self) -> usize {
        usize::try_from(MAX_IMAGE_BYTES).unwrap_or(20 * 1024 * 1024)
    }

    async fn execute(&self, ctx: ToolContext, args: Value) -> Result<ToolOutput, ToolError> {
        let path = args
            .get("path")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|path| !path.is_empty())
            .ok_or_else(|| ToolError::InvalidArgs("path is required".into()))?;
        let resolved = resolve_image_path(&ctx, Path::new(path)).await?;
        let metadata = tokio::fs::metadata(&resolved)
            .await
            .map_err(|error| ToolError::InvalidArgs(format!("cannot read image: {error}")))?;
        if !metadata.is_file() {
            return Err(ToolError::InvalidArgs("path is not a file".into()));
        }
        if metadata.len() > MAX_IMAGE_BYTES {
            return Err(ToolError::InvalidArgs(format!(
                "image is too large: {} bytes (limit {MAX_IMAGE_BYTES})",
                metadata.len()
            )));
        }
        let media_type = media_type(&resolved)?;
        let bytes = tokio::fs::read(&resolved)
            .await
            .map_err(|error| ToolError::InvalidArgs(format!("cannot read image: {error}")))?;
        Ok(ToolOutput {
            parts: vec![ContentPart::Image(ImageContent {
                media_type: media_type.to_owned(),
                source: ImageSource::Base64(base64_encode(&bytes)),
            })],
            is_error: false,
            truncated: false,
        })
    }
}

async fn resolve_image_path(ctx: &ToolContext, path: &Path) -> Result<PathBuf, ToolError> {
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        ctx.cwd.join(path)
    };
    let resolved = tokio::fs::canonicalize(&joined)
        .await
        .map_err(|error| ToolError::InvalidArgs(format!("cannot resolve image path: {error}")))?;
    let canonical_cwd = tokio::fs::canonicalize(&ctx.cwd)
        .await
        .map_err(|error| ToolError::InvalidArgs(format!("cannot resolve workspace: {error}")))?;
    let extra_roots = ctx
        .security
        .readable_roots
        .iter()
        .filter_map(|root| root.canonicalize().ok())
        .collect::<Vec<_>>();
    let readable =
        std::iter::once(canonical_cwd.as_path()).chain(extra_roots.iter().map(PathBuf::as_path));
    if readable.into_iter().any(|root| resolved.starts_with(root)) {
        return Ok(resolved);
    }
    // 显式给了绝对路径时，仍要求它落在 workspace 内；错误信息直接说明边界。
    Err(ToolError::InvalidArgs(format!(
        "image path must be inside the workspace: {}",
        path.display()
    )))
}

fn media_type(path: &Path) -> Result<&'static str, ToolError> {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match extension.as_str() {
        "png" => Ok("image/png"),
        "jpg" | "jpeg" => Ok("image/jpeg"),
        "gif" => Ok("image/gif"),
        "webp" => Ok("image/webp"),
        "bmp" => Ok("image/bmp"),
        "tif" | "tiff" => Ok("image/tiff"),
        _ => Err(ToolError::InvalidArgs(format!(
            "unsupported image extension: {}",
            path.display()
        ))),
    }
}

/// 无依赖 base64；只用于图片内联，不追求流式。
fn base64_encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut output = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let first = chunk[0] as u32;
        let second = chunk.get(1).copied().unwrap_or(0) as u32;
        let third = chunk.get(2).copied().unwrap_or(0) as u32;
        let combined = (first << 16) | (second << 8) | third;
        output.push(ALPHABET[(combined >> 18) as usize & 0x3f] as char);
        output.push(ALPHABET[(combined >> 12) as usize & 0x3f] as char);
        output.push(if chunk.len() > 1 {
            ALPHABET[(combined >> 6) as usize & 0x3f] as char
        } else {
            '='
        });
        output.push(if chunk.len() > 2 {
            ALPHABET[combined as usize & 0x3f] as char
        } else {
            '='
        });
    }
    output
}

#[cfg(test)]
#[path = "view_image_test.rs"]
mod tests;
