//! Existing merge provenance 2 contracts, sharing the original fixtures.
use super::*;

/// Verify computed shapes refuse malformed calls and declarations.
#[test]
fn review_computed_shapes_refuse_malformed_calls_and_declarations() {
    for expression in [
        "mergeConfigX(base, {})",
        "mergeConfig",
        "mergeConfig(base)",
        "mergeConfig(base, variable)",
        "mergeConfig(base + other, {})",
        "other(base, {})",
    ] {
        let source =
            format!("import {{ mergeConfig }} from 'vitest/config'; export default {expression};");
        let original: Vec<char> = source.chars().collect();
        let masked = mask_non_code(&source).unwrap();
        let value = find_export_default_value_start(&masked).unwrap();
        assert!(
            merge_config_overrides_literal(&masked, &original, value..original.len()).is_none(),
            "{expression}"
        );
    }
    for source in [
        "glob.other('./pkg/*')",
        "glob.sync",
        "glob.sync('./pkg/*'",
        "true",
        "false",
        "null",
        "undefined",
        "const entries: string[] = glob.sync('./pkg/*');\nentries",
        "const different = 1;\nentries",
    ] {
        let original: Vec<char> = source.chars().collect();
        let masked = mask_non_code(source).unwrap_or_else(|| original.clone());
        let start = source.rfind('\n').map_or(0, |at| at + 1);
        assert!(
            read_glob_sync_literal(&masked, &original, start..original.len()).is_none(),
            "{source}"
        );
    }
    let source = "import { glob };";
    assert!(!is_imported_from_package(
        &mask_non_code(source).unwrap(),
        &source.chars().collect::<Vec<_>>(),
        "glob",
        &["glob"]
    ));
    let missing = tempfile::tempdir().unwrap();
    assert!(resolve_standalone_config(&missing.path().join("missing.ts")).is_none());
    assert!(resolve_standalone_config(missing.path()).is_none());
}

/// Verify partial glob results keep unknown governance.
#[test]
fn review_partial_glob_results_keep_unknown_governance() {
    let directory = review_fixture(
        "pkg/a/vitest.config.ts",
        "export default { test: { globals: true } }",
    );
    write(
        directory.path(),
        "pkg/b/vitest.config.ts",
        "export default { test: {} }",
    );
    let source =
        "import { glob } from 'glob'\nexport default { test: { projects: glob.sync('./pkg/*') } }";
    let masked = mask_non_code(source).unwrap();
    let original: Vec<char> = source.chars().collect();
    let test_start = original.iter().position(|ch| *ch == ':').unwrap() + 2;
    let test_end = find_matching_delim(&masked, test_start, '{', '}').unwrap();
    let mut budget = Budget {
        entries_visited: MAX_GLOB_WALK_ENTRIES - 2,
        ..Budget::default()
    };
    let set = resolve_projects_array(
        directory.path(),
        &directory.path().join("vitest.config.ts"),
        &masked,
        &original,
        test_start + 1..test_end,
        None,
        &mut budget,
    );
    assert_eq!(set.projects.len(), 1, "{set:?}");
    assert!(set.truncated && set.has_unresolved_entries);
    assert!(set
        .diagnostics
        .iter()
        .any(|note| note.contains("budget exhausted")));
    assert!(matches!(
        set.governing_project(&set.projects[0].base_dir.join("a.test.ts")),
        ProjectGovernance::Unknown { .. }
    ));
}

/// Verify merge chain is bounded.
#[test]
fn review_merge_chain_is_bounded() {
    let directory = tempfile::tempdir().unwrap();
    for n in 0..40 {
        write(directory.path(), &format!("chain{n}.ts"), &format!("import {{ mergeConfig }} from 'vitest/config'\nimport base from './chain{}'\nexport default mergeConfig(base, {{ test: {{}} }})", n + 1));
    }
    write(
        directory.path(),
        "chain40.ts",
        "export default { test: { globals: true } }",
    );
    assert!(resolve_standalone_config(&directory.path().join("chain0.ts")).is_none());
}
