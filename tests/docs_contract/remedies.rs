//! Existing remedies contracts, sharing the original fixtures.
use super::*;

/// The near-duplicate remedy must match in the finding message, Rule::full_description and docs/rules.md prose.
#[test]
fn near_duplicate_remedy_prose_matches_the_message_the_binary_emits() {
    const DELETION_FRAMING: &str = "before deleting";

    let message = near_duplicate_message();

    assert!(
        message.contains("consolidate"),
        "the `near-duplicate-test` message must name consolidation as the remedy: {message}"
    );
    assert!(
        !message.contains(DELETION_FRAMING),
        "the `near-duplicate-test` message must not frame deletion as the decision: {message}"
    );

    let full_description = Rule::NearDuplicateTest.full_description();
    assert!(
        full_description.to_lowercase().contains("consolidat"),
        "the message proposes consolidation, so `Rule::full_description` (which a SARIF consumer \
         reads without a result in hand) must too: {full_description}"
    );
    assert!(
        !full_description.contains(DELETION_FRAMING),
        "`Rule::full_description` still frames the decision as deletion: {full_description}"
    );

    // The Agent Skill bullet is sliced out alone, so a neighbouring bullet cannot supply the remedy.
    let bullet = agent_near_duplicate_bullet();
    assert!(
        bullet.to_lowercase().contains("consolidat"),
        "the Agent Skill's `near-duplicate-test` bullet is what an agent acts on, so it must \
         propose the same remedy the binary emits: {bullet}"
    );

    assert_rules_remedy(DELETION_FRAMING);
}

/// Read the near-duplicate remedy from a completed owned CLI report.
fn near_duplicate_message() -> String {
    let dir = tempfile::tempdir().unwrap();
    write_near_duplicate_fixture(dir.path());
    let prefix = dir.path().join("out");
    let mut cmd = Command::cargo_bin("vitest-dedup").unwrap();
    cmd.arg(dir.path());
    cmd.args(["--reporters", "json", "--output"]);
    cmd.arg(&prefix);
    let _ = cmd.output().unwrap();
    let report_path = prefix.with_extension("json");
    let contents = fs::read_to_string(&report_path).unwrap_or_else(|error| {
        panic!(
            "expected a JSON report at {}: {error}",
            report_path.display()
        )
    });
    let report: serde_json::Value = serde_json::from_str(&contents).unwrap();
    let message = report["findings"]
        .as_array()
        .expect("findings is an array")
        .iter()
        .find(|finding| finding["rule"] == "near-duplicate-test")
        .and_then(|finding| finding["message"].as_str())
        .unwrap_or_else(|| {
            panic!(
                "the near-duplicate fixture must produce a `near-duplicate-test` finding to read \
                 a message from; report was: {report}"
            )
        })
        .to_owned();
    message
}

/// Slice the exact remediation bullet so neighbours cannot supply the expected wording.
fn agent_near_duplicate_bullet() -> String {
    let lines: Vec<&str> = AGENT_SKILL.lines().collect();
    let start = lines
        .iter()
        .position(|line| line.starts_with("- `near-duplicate-test`"))
        .expect(
            "the Agent Skill must carry a `near-duplicate-test` remediation bullet; without it \
             this contract has nothing to check",
        );
    let end = start
        + 1
        + lines[start + 1..]
            .iter()
            .position(|line| line.starts_with("- "))
            .unwrap_or(lines.len() - start - 1);
    lines[start..end].join("\n")
}

/// Verify only prose bullets about this rule, independently of the table and neighbouring rules.
fn assert_rules_remedy(deletion_framing: &str) {
    // Bullet-level slice: a block search lets a neighbouring bullet supply the remedy word.
    let prose: Vec<String> = RULES
        .split("\n\n")
        .filter(|block| !block.trim_start().starts_with('|'))
        .flat_map(|block| block.split("\n- ").map(str::to_owned).collect::<Vec<_>>())
        .filter(|bullet| bullet.contains("`near-duplicate-test`"))
        .collect();
    assert!(
        !prose.is_empty(),
        "no docs/rules.md prose bullet outside the rule table mentions `near-duplicate-test`; either the \
         remedy paragraph was deleted or this contract's parse no longer finds it -- both are \
         failures, not a pass"
    );
    assert!(
        prose
            .iter()
            .any(|block| block.to_lowercase().contains("consolidat")),
        "the message proposes consolidation, but no docs/rules.md prose bullet about \
         `near-duplicate-test` says so; blocks found: {prose:#?}"
    );
    for block in &prose {
        assert!(
            !block.contains(deletion_framing),
            "a docs/rules.md prose bullet still frames `near-duplicate-test` as a deletion decision: \
             {block}"
        );
    }
}
