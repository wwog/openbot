use openbot_core::{AgentId, ModelRef, PromptPlan};
use openbot_model::{ContentPart, ModelItem, ModelToolCall};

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
    let built = builder(10_000).build(&spec("sys"), &history);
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
    let built = builder(30).build(&spec("sys"), &history);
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
    let built = builder(1).build(&spec("sys"), &history);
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
    let built = builder(30).build(&spec("sys"), &history);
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
    let a = builder(1_000).build(&spec("a"), &history);
    let b = builder(1_000).build(&spec("b"), &history);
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
    let built = builder(10_000).build(&spec("sys"), &history);
    assert!(built.token_count >= 1_000);
}
