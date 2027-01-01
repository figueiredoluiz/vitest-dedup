//! Existing merge refusals contracts, sharing the original fixtures.
use super::*;

/// Flat alternatives have a one-element boundary; nested groups multiply at that same ceiling.
#[test]
fn brace_alternatives_keep_exactly_sixty_four_and_refuse_the_next() {
    for count in [64, 65] {
        let names: Vec<_> = (0..count).map(|index| format!("p{index}")).collect();
        let pattern = format!("{{{}}}", names.join(","));
        if count == 64 {
            assert_eq!(listed(&pattern).unwrap(), names);
        } else {
            assert!(matches!(
                brace_alternatives(&pattern),
                BraceAlternatives::TooMany
            ));
        }
    }
    let pattern = |count| {
        format!(
            "{{{}}}/{{x,y}}",
            (0..count)
                .map(|index| format!("p{index}"))
                .collect::<Vec<_>>()
                .join(",")
        )
    };
    let exact = listed(&pattern(32)).unwrap();
    assert_eq!(exact.len(), 64);
    assert_eq!(exact.first().unwrap(), "p0/x");
    assert_eq!(exact.last().unwrap(), "p31/y");
    assert!(matches!(
        brace_alternatives(&pattern(33)),
        BraceAlternatives::TooMany
    ));
}

/// Only a comma alternation with a closing brace is enumerated; nested groups multiply out and
/// an excess is reported as too many rather than cut short.
#[test]
fn brace_alternatives_enumerates_only_comma_groups_within_the_limit() {
    assert!(matches!(
        brace_alternatives("pkg/*"),
        BraceAlternatives::None
    ));
    assert!(matches!(
        brace_alternatives("{pkg,other"),
        BraceAlternatives::None
    ));
    assert!(matches!(
        brace_alternatives("pkg/{1..3}"),
        BraceAlternatives::None
    ));
    assert_eq!(
        listed("a/{b,c}/d").unwrap(),
        ["a/b/d", "a/c/d"],
        "one group"
    );
    assert_eq!(
        listed("{a,b}/{c,d}").unwrap(),
        ["a/c", "a/d", "b/c", "b/d"],
        "groups multiply"
    );
    let wide = format!("{{{}}}/{{x,y}}", "p,".repeat(40) + "q");
    assert!(
        matches!(brace_alternatives(&wide), BraceAlternatives::TooMany),
        "41 x 2 alternatives exceed the limit through a nested group"
    );
    let flat = format!("{{{}q}}", "p,".repeat(70));
    assert!(matches!(
        brace_alternatives(&flat),
        BraceAlternatives::TooMany
    ));
}

/// Without an analysis root the unreadable base is named by its path rather than relative to it.
#[test]
fn an_unreadable_merge_base_is_recorded_without_a_root() {
    let directory = tempfile::tempdir().unwrap();
    write(directory.path(), "base.ts", "export default makeConfig();");
    write(
        directory.path(),
        "merged.ts",
        "import { mergeConfig } from 'vitest/config'\nimport base from './base'\nexport default mergeConfig(base, { test: { globals: true } });",
    );
    let mut refused = false;
    let fields = resolve_standalone_config_bounded(
        None,
        &directory.path().join("merged.ts"),
        None,
        &mut Vec::new(),
        &mut refused,
    )
    .unwrap();
    let reason = fields.refusal.expect("the unreadable base is recorded");
    assert!(reason.contains("could not be read"), "{reason}");
}

/// A group nested inside one that is within the limit can itself exceed it.
#[test]
fn a_nested_brace_group_over_the_limit_is_too_many() {
    let nested = format!("{{a,{{{}q}}}}", "p,".repeat(70));
    assert!(matches!(
        brace_alternatives(&nested),
        BraceAlternatives::TooMany
    ));
}

/// The comparison scope of a config whose `mergeConfig` base cannot be read is an error, so the
/// file is not compared as if the base were absent.
#[test]
fn a_scope_through_an_unreadable_merge_base_is_an_error() {
    let directory = tempfile::tempdir().unwrap();
    write(directory.path(), "base.ts", "export default makeConfig();");
    write(
        directory.path(),
        "merged.ts",
        "import { mergeConfig } from 'vitest/config'\nimport base from './base'\nexport default mergeConfig(base, { test: { globals: true } });",
    );
    assert!(resolved_config_test_scope(&directory.path().join("merged.ts")).is_err());
}

/// A declared `root` that does not exist yet is kept as written rather than refused.
#[test]
fn a_declared_project_root_that_does_not_exist_is_kept_as_written() {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        "export default { test: { projects: [{ test: { name: 'p', root: './later' } }] } };",
    );
    let set = resolve_projects(directory.path());
    assert_eq!(set.projects.len(), 1, "{set:?}");
    assert!(
        set.projects[0].base_dir.ends_with("later"),
        "{:?}",
        set.projects[0].base_dir
    );
    assert!(!set.has_unresolved_entries, "{set:?}");
}

/// Two configs that merge each other have no resolvable chain: the scope is an error and the
/// root config's project set is unresolved rather than built from half a chain.
#[test]
fn a_cyclic_merge_chain_is_refused_for_scope_and_for_projects() {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        "import { mergeConfig } from 'vitest/config'\nimport other from './other'\nexport default mergeConfig(other, { test: { globals: true } });",
    );
    write(
        directory.path(),
        "other.ts",
        "import { mergeConfig } from 'vitest/config'\nimport back from './vitest.config'\nexport default mergeConfig(back, { test: { globals: false } });",
    );
    let error = resolved_config_test_scope(&directory.path().join("vitest.config.ts"))
        .expect_err("a cycle has no scope");
    assert!(error.contains("cyclic"), "{error}");
    let set = resolve_projects(directory.path());
    assert_unresolved_with_diagnostic(&set, "merged default export could not be resolved");
}

/// A named import whose export is not a readable literal makes the scope an error.
#[test]
fn a_named_merge_base_that_is_not_a_literal_is_an_error_for_scope() {
    let directory = tempfile::tempdir().unwrap();
    write(directory.path(), "base.ts", "export const other = {};");
    write(
        directory.path(),
        "merged.ts",
        "import { mergeConfig } from 'vitest/config'\nimport { base } from './base'\nexport default mergeConfig(base, { test: { globals: true } });",
    );
    let error = resolved_config_test_scope(&directory.path().join("merged.ts"))
        .expect_err("the named export is missing");
    assert!(error.contains("export cannot be read"), "{error}");
}

/// An entry left unresolved is a set-level diagnostic and an unresolved entry, not only `Unknown`
/// fields on its project: those are ignored once a later project governs the same files.
#[test]
fn an_unresolved_entry_is_recorded_on_the_set() {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "pkg/vitest.config.ts",
        "export default makeConfig();",
    );
    for (entry, needle) in [
        (
            "{ test: { name: 'a', root: '../outside' } }",
            "resolves outside",
        ),
        ("{ test: someTests }", "sets `test` to something"),
        (
            "'./pkg/vitest.config.ts'",
            "could not be read as a standalone",
        ),
    ] {
        write(
            directory.path(),
            "vitest.config.ts",
            &format!(
                "export default {{ test: {{ projects: [{entry}, {{ test: {{ name: 'b' }} }}] }} }};"
            ),
        );
        let set = resolve_projects(directory.path());
        assert!(set.has_unresolved_entries, "{entry}: {set:?}");
        assert!(
            set.diagnostics.iter().any(|note| note.contains(needle)),
            "{entry}: {:?}",
            set.diagnostics
        );
    }
}
