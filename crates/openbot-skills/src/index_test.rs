use std::fs;
use std::path::Path;

use tempfile::tempdir;

use super::*;
use crate::LOAD_SKILL_TOOL_NAME;

fn write_skill(root: &Path, directory: &str, contents: &str) {
    let directory = root.join(directory);
    fs::create_dir_all(&directory).unwrap();
    fs::write(directory.join("SKILL.md"), contents).unwrap();
}

fn skill_contents(name: &str, description: &str, body: &str) -> String {
    format!("---\nname: {name}\ndescription: {description}\n---\n{body}\n")
}

#[test]
fn scan_sorts_skills_and_records_invalid_entries_as_issues() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    write_skill(
        root,
        "beta",
        &skill_contents("beta", "Beta skill", "beta body"),
    );
    write_skill(
        root,
        "alpha",
        &skill_contents("alpha", "Alpha skill", "alpha body"),
    );
    write_skill(root, "broken", "---\nname: broken\n---\nno description");
    fs::create_dir_all(root.join("not-a-skill")).unwrap();

    let index = SkillIndex::load(root);
    assert_eq!(index.names(), ["alpha", "beta"]);
    assert_eq!(index.issues().len(), 1);
    assert!(index.issues()[0].path.ends_with("broken/SKILL.md"));
    assert!(index.issues()[0].message.contains("description"));
}

#[test]
fn render_index_contains_metadata_only_and_never_the_body() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    write_skill(
        root,
        "alpha",
        &skill_contents("alpha", "Alpha skill", "BODY_SECRET"),
    );
    write_skill(
        root,
        "beta",
        &skill_contents("beta", "Beta skill", "another body"),
    );

    let index = SkillIndex::load(root);
    let prompt = index.render_prompt();
    assert!(prompt.contains("alpha: Alpha skill"));
    assert!(prompt.contains("beta: Beta skill"));
    assert!(prompt.contains(LOAD_SKILL_TOOL_NAME));
    assert!(!prompt.contains("BODY_SECRET"));
    assert!(!prompt.contains("another body"));
    assert!(!prompt.contains("---"));
}

#[test]
fn render_index_respects_budget_and_reports_omissions() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    write_skill(
        root,
        "alpha",
        &skill_contents("alpha", &"a".repeat(500), "body"),
    );
    write_skill(
        root,
        "beta",
        &skill_contents("beta", &"b".repeat(500), "body"),
    );

    let index = SkillIndex::load(root);
    let budget = 470;
    let rendered = index.render_index(budget);
    assert!(rendered.chars().count() <= budget, "budget exceeded");
    assert!(rendered.contains("alpha"));
    assert!(!rendered.contains("beta"));
    assert!(rendered.contains("omitted"), "expected omission marker");
    assert!(index.render_index(0).is_empty());
    assert!(index.render_index(10).is_empty());
}

#[test]
fn load_body_reads_current_file_and_strips_frontmatter() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    write_skill(
        root,
        "alpha",
        &skill_contents("alpha", "Alpha skill", "line one\nline two"),
    );
    let index = SkillIndex::load(root);

    let body = index.load_body("alpha").unwrap();
    assert_eq!(body.name, "alpha");
    assert_eq!(body.body, "line one\nline two");
    assert!(!body.body.contains("description"));
}

#[test]
fn load_body_reports_unknown_deleted_and_changed_skills() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    write_skill(
        root,
        "alpha",
        &skill_contents("alpha", "Alpha skill", "body"),
    );
    let index = SkillIndex::load(root);

    assert_eq!(
        index.load_body("missing").unwrap_err(),
        SkillLoadError::UnknownSkill {
            name: "missing".to_owned()
        }
    );

    let path = index.get("alpha").unwrap().path.clone();
    fs::remove_file(&path).unwrap();
    assert!(matches!(
        index.load_body("alpha").unwrap_err(),
        SkillLoadError::Read { name, .. } if name == "alpha"
    ));

    fs::write(&path, skill_contents("renamed", "Alpha skill", "body")).unwrap();
    assert!(matches!(
        index.load_body("alpha").unwrap_err(),
        SkillLoadError::Changed { expected, actual, .. }
            if expected == "alpha" && actual == "renamed"
    ));
}

#[test]
fn single_skill_root_and_missing_root_are_supported() {
    let temp = tempdir().unwrap();
    let root = temp.path().join("standalone");
    fs::create_dir_all(&root).unwrap();
    fs::write(
        root.join("SKILL.md"),
        skill_contents("standalone", "Standalone skill", "body"),
    )
    .unwrap();

    let index = SkillIndex::load(&root);
    assert_eq!(index.names(), ["standalone"]);

    assert!(SkillIndex::load(temp.path().join("missing")).is_empty());
}

#[test]
fn allowlist_filters_discovered_skills() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    write_skill(root, "alpha", &skill_contents("alpha", "Alpha", "body"));
    write_skill(root, "beta", &skill_contents("beta", "Beta", "body"));

    let index = SkillIndex::load(root).with_allowlist(&["beta".to_owned()]);
    assert_eq!(index.names(), ["beta"]);
    assert_eq!(
        index.load_body("alpha").unwrap_err(),
        SkillLoadError::UnknownSkill {
            name: "alpha".to_owned()
        }
    );
    assert_eq!(
        SkillIndex::load(root).with_allowlist(&[]).names(),
        ["alpha", "beta"]
    );
}

#[test]
fn duplicate_names_keep_the_first_skill_and_record_an_issue() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    write_skill(root, "first", &skill_contents("same", "First", "body"));
    write_skill(root, "second", &skill_contents("same", "Second", "body"));

    let index = SkillIndex::load(root);
    assert_eq!(index.names(), ["same"]);
    assert_eq!(index.get("same").unwrap().description, "First");
    assert_eq!(index.issues().len(), 1);
    assert!(index.issues()[0].message.contains("duplicate skill name"));
}

#[test]
fn oversized_skill_files_are_skipped_without_reading_the_body() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    let oversized = format!(
        "---\nname: huge\ndescription: Huge skill\n---\n{}",
        "x".repeat(usize::try_from(MAX_SKILL_FILE_BYTES).unwrap() + 1)
    );
    write_skill(root, "huge", &oversized);
    write_skill(root, "ok", &skill_contents("ok", "OK", "body"));

    let index = SkillIndex::load(root);
    assert_eq!(index.names(), ["ok"]);
    assert!(
        index
            .issues()
            .iter()
            .any(|issue| issue.message.contains("exceeds"))
    );
}

#[test]
fn a_file_as_root_is_reported_instead_of_panicking() {
    let temp = tempdir().unwrap();
    let file = temp.path().join("not-a-dir");
    fs::write(&file, "x").unwrap();

    let index = SkillIndex::load(&file);
    assert!(index.is_empty());
    assert_eq!(index.issues().len(), 1);
    assert!(index.issues()[0].message.contains("not a directory"));
}
