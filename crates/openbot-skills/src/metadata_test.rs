use super::*;

#[test]
fn parses_metadata_and_strips_frontmatter_from_body() {
    let parsed = parse_skill(
        "---\nname: pdf-processing\ndescription: Extract text and tables from PDFs.\nlicense: MIT\n---\n# PDF\n\nUse pdftotext.\n",
        "fallback",
    )
    .expect("valid skill");

    assert_eq!(parsed.name, "pdf-processing");
    assert_eq!(parsed.description, "Extract text and tables from PDFs.");
    assert_eq!(parsed.body, "# PDF\n\nUse pdftotext.");
}

#[test]
fn missing_name_falls_back_to_directory_name() {
    let parsed = parse_skill("---\ndescription: Does a thing.\n---\nbody", "my-skill")
        .expect("fallback name");
    assert_eq!(parsed.name, "my-skill");
}

#[test]
fn quoted_scalars_and_inline_comments_are_supported() {
    let double = parse_skill(
        "---\nname: \"quoted\"\ndescription: \"Build for AWS: ECS\" # comment\n---\n",
        "fallback",
    )
    .unwrap();
    assert_eq!(double.name, "quoted");
    assert_eq!(double.description, "Build for AWS: ECS");

    let single = parse_skill(
        "---\nname: 'single'\ndescription: 'it''s fine'\n---\n",
        "fallback",
    )
    .unwrap();
    assert_eq!(single.description, "it's fine");

    let plain = parse_skill(
        "---\nname: plain\ndescription: Scan # not part of the value\n---\n",
        "fallback",
    )
    .unwrap();
    assert_eq!(plain.description, "Scan");
}

#[test]
fn block_scalars_fold_or_preserve_lines() {
    let literal = parse_skill(
        "---\nname: literal\ndescription: |\n  line one\n  line two\nlicense: MIT\n---\nbody",
        "fallback",
    )
    .unwrap();
    assert_eq!(literal.description, "line one line two");

    let folded = parse_skill(
        "---\nname: folded\ndescription: >-\n  first line\n  second line\n---\nbody",
        "fallback",
    )
    .unwrap();
    assert_eq!(folded.description, "first line second line");
}

#[test]
fn crlf_and_bom_are_normalized() {
    let parsed = parse_skill(
        "\u{feff}---\r\nname: windows\r\ndescription: Handles CRLF.\r\n---\r\nline1\r\nline2\r\n",
        "fallback",
    )
    .unwrap();
    assert_eq!(parsed.name, "windows");
    assert_eq!(parsed.body, "line1\nline2");
}

#[test]
fn nested_metadata_is_ignored_not_misparsed() {
    let parsed = parse_skill(
        "---\nname: nested\ndescription: Top level.\nmetadata:\n  short-description: Nested\n  name: wrong\n---\n",
        "fallback",
    )
    .unwrap();
    assert_eq!(parsed.name, "nested");
    assert_eq!(parsed.description, "Top level.");
}

#[test]
fn missing_frontmatter_or_description_is_rejected() {
    assert_eq!(
        parse_skill("no frontmatter", "fallback").unwrap_err(),
        SkillParseError::MissingFrontmatter
    );
    assert_eq!(
        parse_skill("---\nname: x\n", "fallback").unwrap_err(),
        SkillParseError::UnterminatedFrontmatter
    );
    assert_eq!(
        parse_skill("---\nname: x\n---\nbody", "fallback").unwrap_err(),
        SkillParseError::MissingField("description")
    );
    assert_eq!(
        parse_skill("---\ndescription: \"\"\n---\n", "fallback").unwrap_err(),
        SkillParseError::MissingField("description")
    );
}

#[test]
fn invalid_names_are_rejected_with_a_stable_reason() {
    let spaced = parse_skill("---\nname: bad name\ndescription: x\n---\n", "fallback")
        .expect_err("spaces are invalid");
    assert!(matches!(
        spaced,
        SkillParseError::InvalidField { field: "name", .. }
    ));

    let long = parse_skill(
        &format!("---\nname: {}\ndescription: x\n---\n", "a".repeat(65)),
        "fallback",
    )
    .expect_err("too long");
    assert!(long.to_string().contains("at most 64"));
}

#[test]
fn empty_fallback_name_is_rejected() {
    let parsed = parse_skill("---\ndescription: x\n---\n", "");
    assert_eq!(parsed.unwrap_err(), SkillParseError::MissingField("name"));
}
