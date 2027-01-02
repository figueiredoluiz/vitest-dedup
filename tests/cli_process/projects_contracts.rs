//! projects contracts for the process-level CLI contracts.
use super::*;

/// Regression fixture for CLI reporting: in source file in a globals true project yields
/// its ambient tests.
#[test]
fn in_source_file_in_a_globals_true_project_yields_its_ambient_tests() {
    let directory = tempfile::tempdir().unwrap();
    write_project(
        directory.path(),
        "globals: true, includeSource: ['src/**/*.ts']",
    );

    let report = run_json(directory.path(), &[]);

    // The ambient in-source test plus the always-recognized companion test.
    assert_eq!(
        report["testsAnalyzed"], 2,
        "the ambient in-source test must be extracted under `globals: true`: {report:#?}"
    );
    assert_eq!(report["incomplete"], false);
}

/// Regression fixture for CLI reporting: in source file in a globals false project yields
/// no ambient test.
#[test]
fn in_source_file_in_a_globals_false_project_yields_no_ambient_test() {
    // Same file, same `includeSource`, only `globals` differs: the ambient `test(...)` call
    // is correctly *not* recognized as Vitest here, so only the companion test is counted --
    // confirming the fix carries the project's real answer through rather than defaulting
    // every in-source file to `Enabled`.
    let directory = tempfile::tempdir().unwrap();
    write_project(
        directory.path(),
        "globals: false, includeSource: ['src/**/*.ts']",
    );

    let report = run_json(directory.path(), &[]);

    assert_eq!(
        report["testsAnalyzed"], 1,
        "expected only the companion test: {report:#?}"
    );
    assert_eq!(report["incomplete"], false);
}

/// Regression fixture for CLI reporting: in source file whose projects globals is unknown
/// marks the run incomplete.
#[test]
fn in_source_file_whose_projects_globals_is_unknown_marks_the_run_incomplete() {
    // The admitting project's own `globals` cannot be read. Falling back to the
    // repository-wide answer here would recreate the silent-omission bug this fix closes --
    // this must surface as incompleteness instead, both in the report and in the exit code
    // under `--fail-on-incomplete`. The companion test keeps `tests` non-empty, so this
    // incompleteness is provably coming from the `project_globals` handling under test, not
    // from `run()`'s generic "zero tests extracted" guard.
    let directory = tempfile::tempdir().unwrap();
    write_project(
        directory.path(),
        "globals: someHelper(), includeSource: ['src/**/*.ts']",
    );

    let report = run_json(directory.path(), &[]);
    assert_eq!(
        report["testsAnalyzed"], 1,
        "the ambient in-source test must not be analyzed under unresolved `globals`: {report:#?}"
    );
    assert_eq!(
        report["incomplete"], true,
        "an in-source file whose governing project's `globals` is unresolved must mark the \
             run incomplete rather than silently falling back: {report:#?}"
    );

    assert_fail_on_incomplete_is_operational_error(directory.path());
}

/// Regression fixture for CLI reporting: ordinary file whose projects globals is unknown
/// marks the run incomplete.
#[test]
fn ordinary_file_whose_projects_globals_is_unknown_marks_the_run_incomplete() {
    // `sub/ambient.test.ts` is governed by the `sub` project (matched via its `include`
    // glob, not `includeSource`), whose own `globals` cannot be read. Before this fix,
    // `ProjectSet::globals_for`'s `Unknown` fell through `main.rs`'s `_ => globals` catch-all
    // straight to the repository-wide answer, silently dropping the ambient test. It must
    // instead mark the run incomplete and fail under `--fail-on-incomplete`, exactly like the
    // `includeSource` sibling above.
    let directory = tempfile::tempdir().unwrap();
    write_projects_config(directory.path());

    let report = run_json(directory.path(), &[]);
    assert_eq!(
        report["testsAnalyzed"], 1,
        "the ambient test must not be analyzed under unresolved `globals`: {report:#?}"
    );
    assert_eq!(
        report["incomplete"], true,
        "a file whose governing `test.projects` entry has unresolved `globals` must mark \
             the run incomplete rather than silently falling back: {report:#?}"
    );

    assert_fail_on_incomplete_is_operational_error(directory.path());
}

/// Regression fixture for CLI reporting: file governed by no project still uses the
/// repository wide fallback.
#[test]
fn file_governed_by_no_project_still_uses_the_repository_wide_fallback() {
    // No `vitest.config.*`/`vite.config.*` at all: `resolve_projects` reports
    // `config_found == false`, so `run()` passes `project_scoping = None` to `discovery::
    // discover` and every file's `ProjectSet::governing_project` is `NotIncluded` -- no
    // project exists to have an unreadable answer, so this is the ordinary case the
    // repository-wide fallback exists for, and must stay complete. This guards against
    // over-correcting the fix above into failing closed on `NotIncluded` too, which would
    // flip every plain, config-less repository to incomplete.
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("thing.test.ts"), ORDINARY_TEST).unwrap();

    let report = run_json(directory.path(), &[]);
    assert_eq!(report["testsAnalyzed"], 1, "{report:#?}");
    assert_eq!(
        report["incomplete"], false,
        "a file governed by no project must fall back to the repository-wide answer, not \
             be treated as a failure to determine `globals`: {report:#?}"
    );
}

/// Pins the exact substring `scripts/check/run-external-corpus.mjs` greps for.
///
/// That gate has no structured surface for the resolved globals mode -- the JSONL summary
/// carries `filesGlobalsUndetermined`, which counts files whose mode could not be determined
/// and therefore stays at zero when detection reaches a *confidently wrong* answer. The one
/// place the run states which mode it actually resolved is this stderr announcement, so the
/// gate compares its presence against each project's `expectedGlobalsDetection`.
///
/// Matching on prose is what `AnalysisResult::unresolved_tests`' doc comment warns against:
/// reword the sentence and the gate silently concludes every project derives `globals: false`,
/// which is a pass. This test is the tripwire that makes such a reword fail here instead.
///
/// Both directions are asserted deliberately. Checking only the `globals: true` arm would let
/// a detector that announced enablement unconditionally keep this green while destroying the
/// gate's ability to tell the two modes apart -- the marker has to be a biconditional for the
/// mode, not merely a string that appears sometimes.
#[test]
fn globals_true_announcement_matches_the_string_the_corpus_gate_greps_for() {
    // Keep byte-identical to `GLOBALS_ENABLED_MARKER` in
    // `scripts/check/run-external-corpus.mjs`.
    const MARKER: &str = "sets `test.globals = true`";

    // Same corpus in both projects, differing only in the config's `globals` value, so the
    // marker's presence can be attributed to detection and to nothing else.
    let run_with_config = |config: &str| {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(directory.path().join("vitest.config.ts"), config).unwrap();
        std::fs::write(
            directory.path().join("a.test.ts"),
            r#"
                    import { describe, it, expect } from 'vitest';
                    describe('s', () => {
                        it('a', () => { expect(1).toBe(1); });
                    });
                "#,
        )
        .unwrap();
        let (code, stdout, stderr) = run_cli(
            directory.path(),
            &[
                "--reporters",
                "json",
                "--output",
                directory.path().join("report").to_str().unwrap(),
            ],
        );
        assert_eq!(code, Some(0), "{stdout}\n{stderr}");
        stderr
    };

    let enabled = run_with_config("export default { test: { globals: true } }\n");
    assert!(
        enabled.contains(MARKER),
        "a `globals: true` config must announce itself in the exact words the corpus gate \
             matches ({MARKER:?}); rewording it breaks that gate silently: {enabled}"
    );

    let disabled = run_with_config("export default { test: { globals: false } }\n");
    assert!(
        !disabled.contains(MARKER),
        "a `globals: false` config must not print the enablement marker, or the corpus gate \
             cannot tell the two derived modes apart: {disabled}"
    );
}

/// A statically readable `mergeConfig` with no `test` object on either side governs no
/// comparison dimension. It must not partition its test away from an otherwise identical
/// peer under the analysis root.
#[test]
fn a_testless_merge_config_does_not_hide_a_cross_file_duplicate() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::create_dir_all(root.join("configured")).unwrap();
    std::fs::create_dir_all(root.join("plain")).unwrap();
    std::fs::write(
        root.join("configured/base.ts"),
        "export default { plugins: [] };",
    )
    .unwrap();
    std::fs::write(
        root.join("configured/vitest.config.ts"),
        "import { mergeConfig } from 'vitest/config';\n\
             import base from './base';\n\
             export default mergeConfig(base, { resolve: {} });",
    )
    .unwrap();
    let test_body = |title: &str| {
        format!(
            "import {{ expect, test }} from 'vitest';\n\n\
                 test('{title}', () => {{\n\
                   expect(1 + 1).toBe(2);\n\
                 }});\n"
        )
    };
    std::fs::write(root.join("configured/first.test.ts"), test_body("first")).unwrap();
    std::fs::write(root.join("plain/second.test.ts"), test_body("second")).unwrap();

    let report = run_json(root, &[]);
    assert_eq!(report["testsAnalyzed"], 2, "{report:#?}");
    assert_eq!(report["incomplete"], false, "{report:#?}");
    let findings = report["findings"].as_array().unwrap();
    assert_eq!(
        findings.len(),
        1,
        "the duplicate must not be hidden: {report:#?}"
    );
    assert_eq!(findings[0]["rule"], "cross-file-duplicate");
}

/// S2's second half, at the boundary where the two outputs meet: an unresolved
/// `test.projects` entry degrades the run in the JSON report even when every discovered
/// file attributes to a readable project. Thirteen repositories in the 2026-09-27 scan
/// printed the "project map is incomplete" warning with `projectConfigDegraded: false`,
/// because only discovery's fell-through-to-defaults path set the flag.
#[test]
fn an_unresolved_projects_entry_degrades_the_json_run_even_when_every_file_attributes() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("pkg");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(
        src.join("api.spec.ts"),
        "import { it } from 'vitest'; it('works', () => {});\n",
    )
    .unwrap();
    // Entry ORDER is the whole discrimination, and the first draft of this test got it
    // wrong. With the unreadable entry declared AFTER the project that matches, the file is
    // `IncludeDegraded` and discovery raises `project_config_degraded` on its own -- the test
    // passed identically with the fix reverted, measured. Declared BEFORE, "later wins"
    // settles attribution in `pkg`'s favour, discovery stays silent, and the only thing that
    // knows the map was incomplete is the CLI. Reverted, this run reports
    // `incomplete: false` with every cause clear while stderr prints "the Vitest project map
    // is incomplete" -- the exact disagreement S2's second half is about.
    std::fs::write(
            dir.path().join("vitest.config.ts"),
            "import { makeProjects } from './projects';\nexport default defineConfig({ test: { projects: [makeProjects('other'), { test: { name: 'pkg', include: ['pkg/**/*.spec.ts'] } }] } });",
        )
        .unwrap();
    let report = run_json(dir.path(), &[]);
    assert_eq!(
        report["testsAnalyzed"],
        serde_json::json!(1),
        "precondition: the file still attributes and is analyzed -- this is not a zero-file \
             run wearing a different hat: {report}"
    );
    assert_eq!(
        report["incompleteCauses"]["projectConfigDegraded"],
        serde_json::json!(true),
        "the flag must say what the stderr banner says: {}",
        report["incompleteCauses"]
    );
    assert_eq!(
        report["incomplete"],
        serde_json::json!(true),
        "and the aggregate a CI consumer actually branches on must follow: {report}"
    );
}
