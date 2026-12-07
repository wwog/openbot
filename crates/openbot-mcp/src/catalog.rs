//! MCP 工具目录：模型可见名称、schema、风险与 Tool 适配。
//! 负责把 raw MCP 工具映射为 OpenBot Tool；不负责 server 生命周期（client.rs）。
//! 不可映射的工具跳过并记录 issue；能力缺失向上返回结构化错误，不返回空目录。

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use openbot_core::RiskLevel;
use openbot_model::{ContentPart, ImageContent, ImageSource};
use openbot_tools::tool::truncate_utf8;
use openbot_tools::{Tool, ToolContext, ToolError, ToolOutput, ToolRegistry};
use rmcp::model::{CallToolResult, ContentBlock, ToolAnnotations};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::client::McpClient;
use crate::error::McpError;

/// 模型可见工具名前缀，与 codex `mcp__{server}__{tool}` 对齐。
pub const MCP_TOOL_PREFIX: &str = "mcp__";
/// 多数 provider 的函数名上限；超长名称用稳定哈希截断。
pub const MAX_MODEL_TOOL_NAME_BYTES: usize = 64;
/// MCP 工具默认执行超时；registry 仍会再包一层。
pub const DEFAULT_TOOL_TIMEOUT: Duration = Duration::from_secs(120);
pub const DEFAULT_MAX_OUTPUT_BYTES: usize = 64 * 1024;

/// MCP 工具注解；只是 server 的提示，不构成安全边界。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct McpToolAnnotations {
    pub read_only: bool,
    pub destructive: bool,
    pub idempotent: bool,
    pub open_world: bool,
}

impl McpToolAnnotations {
    #[must_use]
    pub fn from_annotations(annotations: Option<&ToolAnnotations>) -> Self {
        let flag = |value: Option<bool>| value.unwrap_or(false);
        Self {
            read_only: flag(annotations.and_then(|annotations| annotations.read_only_hint)),
            destructive: flag(annotations.and_then(|annotations| annotations.destructive_hint)),
            idempotent: flag(annotations.and_then(|annotations| annotations.idempotent_hint)),
            open_world: flag(annotations.and_then(|annotations| annotations.open_world_hint)),
        }
    }
}

/// 一条目录项：raw 名称用于协议调用，callable_name 用于模型。
#[derive(Clone, Debug, PartialEq)]
pub struct McpToolEntry {
    pub server: String,
    pub raw_name: String,
    pub callable_name: String,
    pub description: String,
    pub input_schema: Value,
    pub annotations: McpToolAnnotations,
}

impl McpToolEntry {
    /// destructive 优先于 read_only，冲突时按高风险处理。
    #[must_use]
    pub fn risk(&self) -> RiskLevel {
        if self.annotations.destructive {
            RiskLevel::High
        } else if self.annotations.read_only {
            RiskLevel::Low
        } else {
            RiskLevel::Medium
        }
    }
}

/// 被跳过或降级的工具；调用方应展示/记录，而不是假装目录完整。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McpCatalogIssue {
    pub tool: String,
    pub reason: String,
}

/// 某 server 的工具目录；条目按 callable_name 排序保证 prompt 稳定。
pub struct McpToolCatalog {
    server: String,
    client: Arc<McpClient>,
    entries: Vec<McpToolEntry>,
    issues: Vec<McpCatalogIssue>,
    tool_timeout: Duration,
    max_output_bytes: usize,
}

impl std::fmt::Debug for McpToolCatalog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpToolCatalog")
            .field("server", &self.server)
            .field("entries", &self.entries)
            .field("issues", &self.issues)
            .finish_non_exhaustive()
    }
}

impl McpToolCatalog {
    /// 便捷入口：spawn stdio server、完成握手并拉取目录。
    /// 组合根用它把 `McpServerRef` 变成可注册的 Tool 集合。
    pub async fn connect_stdio(
        server: impl Into<String>,
        command: &crate::transport::McpServerCommand,
        config: crate::client::McpClientConfig,
    ) -> Result<Self, McpError> {
        let transport = crate::transport::StdioTransport::spawn(command).map_err(|error| {
            McpError::Transport {
                message: error.to_string(),
            }
        })?;
        let client = Arc::new(McpClient::connect(transport, config).await?);
        Self::load(server, client).await
    }

    /// 拉取并映射工具；list_tools 失败或能力缺失向上返回错误。
    pub async fn load(server: impl Into<String>, client: Arc<McpClient>) -> Result<Self, McpError> {
        let server = server.into();
        if server.trim().is_empty() {
            return Err(McpError::InvalidArguments {
                message: "mcp server name must be non-empty".to_owned(),
            });
        }

        let tools = client.list_tools().await?;
        let mut entries = Vec::new();
        let mut issues = Vec::new();
        let mut used_names = HashSet::new();

        for tool in tools {
            let raw_name = tool.name.to_string();
            if raw_name.trim().is_empty() {
                issues.push(McpCatalogIssue {
                    tool: raw_name,
                    reason: "empty tool name".to_owned(),
                });
                continue;
            }
            let (input_schema, note) = match normalize_schema((*tool.input_schema).clone()) {
                Ok(schema) => schema,
                Err(reason) => {
                    issues.push(McpCatalogIssue {
                        tool: raw_name,
                        reason,
                    });
                    continue;
                }
            };
            if let Some(reason) = note {
                issues.push(McpCatalogIssue {
                    tool: raw_name.clone(),
                    reason,
                });
            }

            let callable_name = model_tool_name(&server, &raw_name);
            if !used_names.insert(callable_name.clone()) {
                issues.push(McpCatalogIssue {
                    tool: raw_name,
                    reason: format!("duplicate model-visible name `{callable_name}`"),
                });
                continue;
            }
            let description = tool
                .description
                .as_deref()
                .map(str::trim)
                .filter(|description| !description.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| format!("MCP tool `{raw_name}` from server `{server}`"));
            entries.push(McpToolEntry {
                server: server.clone(),
                raw_name,
                callable_name,
                description,
                input_schema,
                annotations: McpToolAnnotations::from_annotations(tool.annotations.as_ref()),
            });
        }

        entries.sort_by(|left, right| left.callable_name.cmp(&right.callable_name));
        Ok(Self {
            server,
            client,
            entries,
            issues,
            tool_timeout: DEFAULT_TOOL_TIMEOUT,
            max_output_bytes: DEFAULT_MAX_OUTPUT_BYTES,
        })
    }

    /// 覆盖单个工具的执行超时；registry 的 timeout 会再包一层。
    #[must_use]
    pub fn with_tool_timeout(mut self, timeout: Duration) -> Self {
        self.tool_timeout = timeout;
        self
    }

    #[must_use]
    pub fn with_max_output_bytes(mut self, max_output_bytes: usize) -> Self {
        self.max_output_bytes = max_output_bytes;
        self
    }

    #[must_use]
    pub fn server(&self) -> &str {
        &self.server
    }

    #[must_use]
    pub fn entries(&self) -> &[McpToolEntry] {
        &self.entries
    }

    #[must_use]
    pub fn issues(&self) -> &[McpCatalogIssue] {
        &self.issues
    }

    #[must_use]
    pub fn entry(&self, callable_name: &str) -> Option<&McpToolEntry> {
        self.entries
            .iter()
            .find(|entry| entry.callable_name == callable_name)
    }

    /// 生成适配器；每个适配器共享同一个 client。
    #[must_use]
    pub fn tools(&self) -> Vec<Arc<dyn Tool>> {
        self.entries
            .iter()
            .map(|entry| {
                Arc::new(McpToolAdapter {
                    client: self.client.clone(),
                    entry: entry.clone(),
                    timeout: self.tool_timeout,
                    max_output_bytes: self.max_output_bytes,
                }) as Arc<dyn Tool>
            })
            .collect()
    }

    /// 注册进 ToolRegistry；重名冲突显式失败。
    pub fn register_into(&self, registry: &mut ToolRegistry) -> Result<(), ToolError> {
        for tool in self.tools() {
            registry.register(tool)?;
        }
        Ok(())
    }
}

/// 计算模型可见名称；非法字符替换为 `_`，超长时截断并附稳定哈希。
#[must_use]
pub fn model_tool_name(server: &str, tool: &str) -> String {
    let qualified = format!(
        "{MCP_TOOL_PREFIX}{}__{}",
        sanitize_segment(server),
        sanitize_segment(tool)
    );
    if qualified.len() <= MAX_MODEL_TOOL_NAME_BYTES {
        return qualified;
    }
    let hash = short_hash(&qualified);
    let keep = MAX_MODEL_TOOL_NAME_BYTES - 2 - hash.len();
    format!("{}__{}", &qualified[..keep], hash)
}

struct McpToolAdapter {
    client: Arc<McpClient>,
    entry: McpToolEntry,
    timeout: Duration,
    max_output_bytes: usize,
}

#[async_trait]
impl Tool for McpToolAdapter {
    fn name(&self) -> &str {
        &self.entry.callable_name
    }

    fn description(&self) -> &str {
        &self.entry.description
    }

    fn parameters(&self) -> Value {
        self.entry.input_schema.clone()
    }

    fn risk(&self, _args: &Value) -> RiskLevel {
        self.entry.risk()
    }

    fn timeout(&self) -> Duration {
        self.timeout
    }

    fn max_output_bytes(&self) -> usize {
        self.max_output_bytes
    }

    async fn execute(&self, ctx: ToolContext, args: Value) -> Result<ToolOutput, ToolError> {
        if ctx.cancel.is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        let result = self
            .client
            .call_tool_with_cancel(&self.entry.raw_name, args, Some(&ctx.cancel))
            .await
            .map_err(map_mcp_tool_error)?;
        Ok(self.to_output(result))
    }
}

impl McpToolAdapter {
    fn to_output(&self, result: CallToolResult) -> ToolOutput {
        let had_content = !result.content.is_empty();
        let mut remaining = self.max_output_bytes;
        let mut truncated = false;
        let mut parts = Vec::new();

        for content in result.content {
            match content {
                ContentBlock::Text(text) => {
                    let (text, cut) = truncate_utf8(&text.text, remaining);
                    truncated |= cut;
                    remaining = remaining.saturating_sub(text.len());
                    if !text.is_empty() {
                        parts.push(ContentPart::Text(text));
                    }
                }
                ContentBlock::Image(image) => {
                    if image.data.len() > remaining {
                        truncated = true;
                        parts.push(ContentPart::Text(format!(
                            "[mcp: image omitted ({}, {} bytes)]",
                            image.mime_type,
                            image.data.len()
                        )));
                    } else {
                        remaining -= image.data.len();
                        parts.push(ContentPart::Image(ImageContent {
                            media_type: image.mime_type,
                            source: ImageSource::Base64(image.data),
                        }));
                    }
                }
                ContentBlock::Audio(audio) => {
                    let marker = unsupported_marker("audio", Some(&audio.mime_type));
                    push_marker(&mut parts, &mut remaining, &mut truncated, marker);
                }
                ContentBlock::Resource(resource) => {
                    let uri = match &resource.resource {
                        rmcp::model::ResourceContents::TextResourceContents { uri, .. }
                        | rmcp::model::ResourceContents::BlobResourceContents { uri, .. } => {
                            uri.as_str()
                        }
                        _ => "unknown",
                    };
                    let marker = unsupported_marker("resource", Some(uri));
                    push_marker(&mut parts, &mut remaining, &mut truncated, marker);
                }
                ContentBlock::ResourceLink(link) => {
                    let marker = unsupported_marker("resource_link", Some(&link.uri));
                    push_marker(&mut parts, &mut remaining, &mut truncated, marker);
                }
                _ => {
                    let marker = unsupported_marker("unknown", None);
                    push_marker(&mut parts, &mut remaining, &mut truncated, marker);
                }
            }
        }

        if parts.is_empty() {
            let text = if had_content {
                // 所有内容都被预算截光时仍要给模型一个明确信号，而不是空结果。
                truncated = true;
                "[mcp: output truncated]".to_owned()
            } else {
                match result.structured_content {
                    Some(structured) => serde_json::to_string_pretty(&structured)
                        .unwrap_or_else(|_| structured.to_string()),
                    None => "(mcp tool returned no content)".to_owned(),
                }
            };
            let (text, cut) = truncate_utf8(&text, self.max_output_bytes);
            if text.is_empty() {
                parts.push(ContentPart::Text("[mcp: output truncated]".to_owned()));
            } else {
                truncated |= cut;
                parts.push(ContentPart::Text(text));
            }
        }

        ToolOutput {
            parts,
            is_error: result.is_error.unwrap_or(false),
            truncated,
        }
    }
}

fn map_mcp_tool_error(error: McpError) -> ToolError {
    match error {
        McpError::Cancelled { .. } => ToolError::Cancelled,
        error if error.is_unavailable() => ToolError::Unavailable(error.to_string()),
        error => ToolError::Internal(error.to_string()),
    }
}

fn unsupported_marker(kind: &str, summary: Option<&str>) -> String {
    match summary.filter(|summary| !summary.is_empty()) {
        Some(summary) => format!("[mcp: unsupported content type `{kind}`: {summary}]"),
        None => format!("[mcp: unsupported content type `{kind}`]"),
    }
}

fn push_marker(
    parts: &mut Vec<ContentPart>,
    remaining: &mut usize,
    truncated: &mut bool,
    marker: String,
) {
    let (text, cut) = truncate_utf8(&marker, *remaining);
    *truncated |= cut;
    *remaining = remaining.saturating_sub(text.len());
    if !text.is_empty() {
        parts.push(ContentPart::Text(text));
    }
}

fn normalize_schema(mut map: Map<String, Value>) -> Result<(Value, Option<String>), String> {
    match map.get("type").and_then(Value::as_str) {
        None => {
            map.insert("type".to_owned(), json!("object"));
        }
        Some("object") => {}
        Some(other) => {
            return Err(format!("inputSchema type `{other}` is not `object`"));
        }
    }
    Ok((Value::Object(map), None))
}

fn sanitize_segment(segment: &str) -> String {
    let sanitized: String = segment
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || character == '-' || character == '_' {
                character
            } else {
                '_'
            }
        })
        .collect();
    if sanitized.is_empty() {
        "unnamed".to_owned()
    } else {
        sanitized
    }
}

fn short_hash(input: &str) -> String {
    let digest = Sha256::digest(input.as_bytes());
    digest
        .iter()
        .take(4)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
#[path = "catalog_test.rs"]
mod tests;
