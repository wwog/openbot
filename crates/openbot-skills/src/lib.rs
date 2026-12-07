//! openbot-skills：SKILL.md 索引与渐进加载。
//! 负责 frontmatter 解析、目录扫描、prompt 元数据片段和 `load_skill` 工具；
//! 不负责 AgentSpec 配置、MCP、审批或上下文预算（上层负责）。
//! 正文只按需读取，索引与 prompt 中不得出现正文内容。

pub mod index;
pub mod metadata;
pub mod tool;

pub use index::{
    DEFAULT_INDEX_BUDGET_CHARS, MAX_SKILL_FILE_BYTES, MAX_SKILLS, SkillBody, SkillIndex,
    SkillIssue, SkillLoadError,
};
pub use metadata::{MAX_NAME_CHARS, ParsedSkill, SkillMetadata, SkillParseError, parse_skill};
pub use tool::{DEFAULT_MAX_OUTPUT_BYTES, LoadSkillTool, load_skill_tool};

/// 模型可见的渐进加载工具名，prompt index 与工具定义必须一致。
pub const LOAD_SKILL_TOOL_NAME: &str = "load_skill";
