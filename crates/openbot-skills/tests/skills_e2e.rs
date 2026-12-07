//! SKILL.md 端到端契约：真实目录扫描 → prompt 元数据 → ToolRegistry 按需加载正文。

use std::fs;
use std::sync::Arc;

use openbot_skills::{SkillIndex, load_skill_tool};
use openbot_tools::{ToolContext, ToolRegistry};
use serde_json::json;
use tempfile::tempdir;

fn write_skill(root: &std::path::Path, name: &str, description: &str, body: &str) {
    let directory = root.join(name);
    fs::create_dir_all(&directory).unwrap();
    fs::write(
        directory.join("SKILL.md"),
        format!("---\nname: {name}\ndescription: {description}\n---\n{body}\n"),
    )
    .unwrap();
}

#[tokio::test]
async fn index_prompt_and_on_demand_body_round_trip() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    write_skill(root, "writer", "Write release notes.", "BODY_SENTINEL_V1");
    write_skill(root, "reviewer", "Review a diff.", "Review body.");

    let index = Arc::new(SkillIndex::load(root));
    assert!(index.issues().is_empty());
    assert_eq!(index.names(), ["reviewer", "writer"]);

    let prompt = index.render_prompt();
    assert!(prompt.contains("reviewer: Review a diff."));
    assert!(prompt.contains("writer: Write release notes."));
    assert!(prompt.contains("load_skill"));
    assert!(!prompt.contains("BODY_SENTINEL_V1"));
    assert!(!prompt.contains("Review body."));

    let mut registry = ToolRegistry::new();
    registry.register(load_skill_tool(index.clone())).unwrap();
    let output = registry
        .execute(
            "load_skill",
            ToolContext::new("."),
            json!({ "name": "writer" }),
        )
        .await
        .unwrap();
    assert_eq!(output.text_content(), "BODY_SENTINEL_V1");

    // 正文按需读取：索引建立后文件更新，下一次加载必须看到新内容。
    write_skill(root, "writer", "Write release notes.", "BODY_SENTINEL_V2");
    let output = registry
        .execute(
            "load_skill",
            ToolContext::new("."),
            json!({ "name": "writer" }),
        )
        .await
        .unwrap();
    assert_eq!(output.text_content(), "BODY_SENTINEL_V2");
}
