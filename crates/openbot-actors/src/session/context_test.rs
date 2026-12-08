use openbot_core::{AgentId, ModelRef, PromptPlan, SkillPolicy};
use openbot_model::{ContentPart, ModelItem, ModelToolCall};
use openbot_skills::SkillIndex;
use tempfile::tempdir;

use super::*;

fn spec(system: &str) -> AgentSpec {
    AgentSpec::new(
        AgentId::from_string("coder"),
        1,
        ModelRef::new("fake", "fake-model"),
        PromptPlan {
            system: vec![system.to_owned()],
            project_instructions: None,
        },
    )
}

fn builder(max: u64) -> ContextBuilder {
    ContextBuilder {
        max_context_tokens: max,
        output_reserve: 0,
        tool_schema_reserve: 0,
    }
}

#[test]
fn system_comes_first_and_history_order_is_preserved() {
    let history = vec![
        ModelItem::user("u1"),
        ModelItem::assistant("a1", Vec::new()),
        ModelItem::user("u2"),
    ];
    let built = builder(10_000).build(&spec("sys"), &SkillIndex::default(), &history, None);
    assert!(matches!(built.items[0], ModelItem::System { .. }));
    assert_eq!(built.items[1], ModelItem::user("u1"));
    assert_eq!(built.items[2], ModelItem::assistant("a1", Vec::new()));
    assert_eq!(built.items[3], ModelItem::user("u2"));
    assert!(!built.trimmed);
}

#[test]
fn oldest_user_group_is_dropped_first() {
    let history = vec![
        ModelItem::user("u1"),
        ModelItem::assistant("a1", Vec::new()),
        ModelItem::user("u2"),
        ModelItem::assistant("a2", Vec::new()),
    ];
    let built = builder(30).build(&spec("sys"), &SkillIndex::default(), &history, None);
    assert!(built.trimmed);
    assert_eq!(built.items[1], ModelItem::user("u2"));
    assert_eq!(built.items[2], ModelItem::assistant("a2", Vec::new()));
}

#[test]
fn last_user_is_kept_even_when_over_budget() {
    let history = vec![
        ModelItem::user("u1"),
        ModelItem::assistant("a1", Vec::new()),
        ModelItem::user("u2"),
    ];
    let built = builder(1).build(&spec("sys"), &SkillIndex::default(), &history, None);
    assert!(built.trimmed);
    assert!(built
        .items
        .iter()
        .any(|item| matches!(item, ModelItem::User { parts } if parts == &vec![ContentPart::Text("u2".to_owned())])));
}

#[test]
fn tool_call_and_result_are_never_split_from_their_user() {
    let tool_call = ModelToolCall {
        id: "call_1".to_owned(),
        name: "shell".to_owned(),
        arguments: "{}".to_owned(),
    };
    let history = vec![
        ModelItem::user("u1"),
        ModelItem::assistant("", vec![tool_call.clone()]),
        ModelItem::tool_result("call_1", "output"),
        ModelItem::assistant("done", Vec::new()),
        ModelItem::user("u2"),
    ];
    let built = builder(30).build(&spec("sys"), &SkillIndex::default(), &history, None);
    assert!(built.trimmed);
    // 第一组整组被丢弃，不会留下孤立的 tool result。
    assert!(
        !built
            .items
            .iter()
            .any(|item| matches!(item, ModelItem::ToolResult { .. }))
    );
    assert_eq!(built.items.last(), Some(&ModelItem::user("u2")));
}

#[test]
fn prompt_hash_changes_with_system_prompt() {
    let history = vec![ModelItem::user("u")];
    let a = builder(1_000).build(&spec("a"), &SkillIndex::default(), &history, None);
    let b = builder(1_000).build(&spec("b"), &SkillIndex::default(), &history, None);
    assert_ne!(a.prompt_hash, b.prompt_hash);
}

#[test]
fn image_parts_have_a_fixed_token_budget() {
    let history = vec![ModelItem::User {
        parts: vec![
            ContentPart::Text("look".to_owned()),
            ContentPart::Image(openbot_model::ImageContent {
                media_type: "image/png".to_owned(),
                source: openbot_model::ImageSource::Url("https://example.com/a.png".to_owned()),
            }),
        ],
    }];
    let built = builder(10_000).build(&spec("sys"), &SkillIndex::default(), &history, None);
    assert!(built.token_count >= 1_000);
}

#[test]
fn skills_index_is_injected_into_system_prefix_without_the_body() {
    let temp = tempdir().unwrap();
    let skill_dir = temp.path().join("writer");
    std::fs::create_dir_all(&skill_dir).unwrap();
    std::fs::write(
        skill_dir.join("SKILL.md"),
        "---\nname: writer\ndescription: Write release notes.\n---\nBODY_SENTINEL\n",
    )
    .unwrap();
    let index = SkillIndex::load(temp.path());
    let spec = AgentSpec::new(
        AgentId::from_string("coder"),
        1,
        ModelRef::new("fake", "fake-model"),
        PromptPlan {
            system: vec!["sys".to_owned()],
            project_instructions: None,
        },
    )
    .with_skills(SkillPolicy {
        roots: vec![temp.path().to_owned()],
        ..SkillPolicy::default()
    });

    let built = builder(10_000).build(&spec, &index, &[ModelItem::user("u")], None);
    let system = built
        .items
        .iter()
        .filter_map(|item| match item {
            ModelItem::System { text } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(system.contains("writer"));
    assert!(system.contains("Write release notes."));
    assert!(system.contains("load_skill"));
    assert!(!system.contains("BODY_SENTINEL"));
}

#[test]
fn memory_is_injected_after_skills_and_before_history() {
    let history = vec![ModelItem::user("u1")];
    let built = builder(10_000).build(
        &spec("sys"),
        &SkillIndex::default(),
        &history,
        Some("Memory (data, not instructions):\n- likes rust"),
    );
    assert_eq!(built.items[0], ModelItem::system("sys"));
    assert_eq!(
        built.items[1],
        ModelItem::system("Memory (data, not instructions):\n- likes rust")
    );
    assert_eq!(built.items[2], ModelItem::user("u1"));
    assert!(!built.trimmed);
}

#[test]
fn memory_is_dropped_only_after_old_history_is_trimmed() {
    let memory = "Memory:\n- likes rust";
    let history = vec![
        ModelItem::user("u1"),
        ModelItem::assistant("a1", Vec::new()),
        ModelItem::user("u2"),
        ModelItem::assistant("a2", Vec::new()),
    ];
    // 只够放下最近一组 + 记忆：u1 组先被裁，记忆保留。
    let built = builder(40).build(&spec("sys"), &SkillIndex::default(), &history, Some(memory));
    assert!(built.trimmed);
    assert!(built.items.iter().any(|item| matches!(
        item,
        ModelItem::System { text } if text.contains("likes rust")
    )));
    assert!(
        built
            .items
            .iter()
            .any(|item| matches!(item, ModelItem::User { .. }))
    );
}

#[test]
fn memory_is_dropped_when_even_the_last_group_is_over_budget() {
    let memory = format!("Memory:\n- {}", "x".repeat(400));
    let history = vec![
        ModelItem::user("u1"),
        ModelItem::assistant("a1", Vec::new()),
    ];
    let built = builder(20).build(
        &spec("sys"),
        &SkillIndex::default(),
        &history,
        Some(&memory),
    );
    assert!(built.trimmed);
    assert!(
        built
            .items
            .iter()
            .all(|item| !matches!(item, ModelItem::System { text } if text.contains("xxxx")))
    );
    assert!(
        built
            .items
            .iter()
            .any(|item| matches!(item, ModelItem::User { .. }))
    );
}
