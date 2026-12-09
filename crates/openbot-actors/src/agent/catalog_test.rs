use std::fs;
use std::sync::Arc;

use openbot_core::{
    AgentId, ApprovalPolicy, McpServerRef, ModelRef, PromptPlan, SkillPolicy, ToolPolicy,
};
use openbot_testkit::fake_model::FakeModelProvider;

use super::*;

fn spec(version: u32) -> AgentSpec {
    AgentSpec::new(
        AgentId::from_string("coder"),
        version,
        ModelRef::new("fake", "fake-model"),
        PromptPlan {
            system: vec!["be precise".to_owned()],
            project_instructions: None,
        },
    )
    .with_tools(ToolPolicy {
        allow: vec!["shell".to_owned()],
        deny: vec![],
        approval: ApprovalPolicy::Never,
    })
}

fn resolver() -> StaticProviderResolver {
    let mut resolver = StaticProviderResolver::new();
    resolver.register(
        "fake",
        "fake-model",
        Arc::new(FakeModelProvider::single_text("ok")),
    );
    resolver
}

#[test]
fn register_is_idempotent_for_same_content() {
    let mut catalog = AgentCatalog::new();
    let first = catalog.register(spec(1)).expect("register");
    let second = catalog.register(spec(1)).expect("idempotent");
    assert_eq!(first, second);
    assert!(catalog.get(&first).is_some());
}

#[test]
fn same_version_with_different_content_conflicts() {
    let mut catalog = AgentCatalog::new();
    let first = catalog.register(spec(1)).expect("register");
    let mut changed = spec(1);
    changed.prompt.system.push("different".to_owned());
    changed.content_hash = changed.compute_content_hash();
    let err = catalog.register(changed).expect_err("conflict");
    assert_eq!(err, AgentError::VersionConflict(first));
}

#[test]
fn invalid_spec_is_rejected_before_storage() {
    let mut catalog = AgentCatalog::new();
    let mut invalid = spec(1);
    invalid.version = 0;
    invalid.content_hash = invalid.compute_content_hash();
    let err = catalog.register(invalid).expect_err("invalid");
    assert!(matches!(err, AgentError::InvalidSpec(_)));
    assert!(
        catalog
            .get(&AgentRef::new(AgentId::from_string("coder"), 0))
            .is_none()
    );
}

#[test]
fn resolve_returns_provider_and_tool_catalog() {
    let mut catalog = AgentCatalog::new();
    let reference = catalog.register(spec(1)).expect("register");
    let resolved = catalog
        .resolve(&reference, &resolver(), Arc::new(ToolRegistry::new()), 42)
        .expect("resolve");
    assert_eq!(resolved.agent_ref(), reference);
    assert_eq!(resolved.resolved_at_ms, 42);
}

#[test]
fn resolve_snapshots_mcp_servers_from_the_spec() {
    let mut spec = spec(1).with_mcp(vec![McpServerRef {
        name: "filesystem".to_owned(),
        command: "server-filesystem".to_owned(),
        args: vec!["/tmp".to_owned()],
        ..McpServerRef::default()
    }]);
    spec.content_hash = spec.compute_content_hash();

    let mut catalog = AgentCatalog::new();
    let reference = catalog.register(spec).expect("register");
    let resolved = catalog
        .resolve(&reference, &resolver(), Arc::new(ToolRegistry::new()), 0)
        .expect("resolve");

    assert_eq!(resolved.mcp.len(), 1);
    assert_eq!(resolved.mcp.server_names(), vec!["filesystem"]);
    assert!(!resolved.mcp.is_empty());
}

#[test]
fn resolve_builds_a_filtered_skill_index() {
    let temp = tempfile::tempdir().unwrap();
    let skills_root = temp.path().join("skills");
    for (name, body) in [("alpha", "alpha body"), ("beta", "beta body")] {
        let directory = skills_root.join(name);
        fs::create_dir_all(&directory).unwrap();
        fs::write(
            directory.join("SKILL.md"),
            format!("---\nname: {name}\ndescription: {name} skill\n---\n{body}\n"),
        )
        .unwrap();
    }

    let mut spec = spec(1).with_skills(SkillPolicy {
        roots: vec![skills_root],
        allow: vec!["beta".to_owned()],
        max_index_chars: 0,
    });
    spec.content_hash = spec.compute_content_hash();

    let mut catalog = AgentCatalog::new();
    let reference = catalog.register(spec).expect("register");
    let resolved = catalog
        .resolve(&reference, &resolver(), Arc::new(ToolRegistry::new()), 0)
        .expect("resolve");

    assert_eq!(resolved.skills.names(), ["beta"]);
    assert_eq!(resolved.skills.load_body("beta").unwrap().body, "beta body");
}

#[test]
fn missing_agent_or_provider_is_explicit() {
    let mut catalog = AgentCatalog::new();
    let reference = catalog.register(spec(1)).expect("register");
    let mut empty = StaticProviderResolver::new();
    let err = catalog
        .resolve(&reference, &empty, Arc::new(ToolRegistry::new()), 0)
        .expect_err("provider");
    assert!(matches!(err, AgentError::ProviderUnavailable(_)));

    empty.register(
        "fake",
        "fake-model",
        Arc::new(FakeModelProvider::single_text("ok")),
    );
    let missing = AgentRef::new(AgentId::from_string("coder"), 99);
    let err = catalog
        .resolve(&missing, &empty, Arc::new(ToolRegistry::new()), 0)
        .expect_err("agent");
    assert!(matches!(err, AgentError::NotFound(_)));
}

#[test]
fn latest_returns_highest_version() {
    let mut catalog = AgentCatalog::new();
    catalog.register(spec(1)).expect("v1");
    catalog.register(spec(3)).expect("v3");
    let latest = catalog
        .latest(&AgentId::from_string("coder"))
        .expect("latest");
    assert_eq!(latest.version, 3);
}

/// 带默认模型的 resolver；静态实现默认返回 None。
struct DefaultedResolver {
    inner: StaticProviderResolver,
    default: Option<ModelRef>,
}

impl ProviderResolver for DefaultedResolver {
    fn resolve(&self, model: &ModelRef) -> Result<Arc<dyn ModelProvider>, AgentError> {
        self.inner.resolve(model)
    }

    fn default_model(&self) -> Option<ModelRef> {
        self.default.clone()
    }
}

#[test]
fn stale_turn_model_falls_back_to_current_default() {
    let mut inner = StaticProviderResolver::new();
    inner.register(
        "deepseek",
        "deepseek-flash",
        Arc::new(FakeModelProvider::single_text("ok")),
    );
    let resolver = DefaultedResolver {
        inner,
        default: Some(ModelRef::new("deepseek", "deepseek-flash")),
    };
    let provider =
        resolve_turn_provider(&resolver, &ModelRef::new("deepseek", "removed")).expect("fallback");
    let _ = provider;
}

#[test]
fn missing_model_without_default_is_an_error() {
    let resolver = DefaultedResolver {
        inner: StaticProviderResolver::new(),
        default: None,
    };
    let error = resolve_turn_provider(&resolver, &ModelRef::new("deepseek", "removed"))
        .err()
        .expect("unavailable");
    assert!(matches!(error, AgentError::ProviderUnavailable(_)));
}
