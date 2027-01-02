//! Existing literals 2 contracts, sharing the original fixtures.
use super::*;

/// Verify per project include excludes a cy file even under globals true.
#[test]
fn per_project_include_excludes_a_cy_file_even_under_globals_true() {
    // A `.cy.ts` file outside the resolved `include` must never be treated as governed,
    // which is what lets a caller refuse to analyze it as a Vitest test under `globals: true`.
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        r#"export default defineConfig({
            test: {
                globals: true,
                include: ['src/**/*.test.ts'],
            },
        });"#,
    );
    let set = resolve_projects(directory.path());
    let cypress_file = directory.path().join("src/component.cy.ts");
    assert_eq!(
        set.governing_project(&cypress_file),
        ProjectGovernance::NotIncluded
    );
    let vitest_file = directory.path().join("src/component.test.ts");
    assert!(matches!(
        set.governing_project(&vitest_file),
        ProjectGovernance::Governed(_)
    ));
}

/// Verify unresolvable projects value forces unknown rather than not included.
#[test]
fn unresolvable_projects_value_forces_unknown_rather_than_not_included() {
    // A real observed shape: `projects: vitestPackages`, a variable, not a literal array.
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        "export default defineConfig({ test: { projects: vitestPackages } });",
    );
    let set = resolve_projects(directory.path());
    assert!(set.projects.is_empty());
    assert!(set.has_unresolved_entries);
    // Case (3): a config file exists (`config_found`) but its project list could not be
    // read -- unlike the no-config case, something genuinely was missed here.
    assert!(set.config_found);
    let file = directory.path().join("packages/a/src/a.test.ts");
    assert!(matches!(
        set.governing_project(&file),
        ProjectGovernance::Unknown { .. }
    ));
}

/// Verify explicit empty projects array is found but declares no projects.
#[test]
fn explicit_empty_projects_array_is_found_but_declares_no_projects() {
    // Case (2): the user explicitly declared zero projects. Distinct from case (1) (no config
    // at all) via `config_found`, and distinct from case (3) (unreadable project list) via
    // `has_unresolved_entries` staying false here.
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        "export default defineConfig({ test: { projects: [] } });",
    );
    let set = resolve_projects(directory.path());
    assert!(set.projects.is_empty());
    assert!(!set.has_unresolved_entries);
    assert!(set.config_found);
}

/// `[...defaultExclude, 'extra']` reads as Vitest's own default list plus the extra.
///
/// Both halves matter and both are asserted. Substituting is reading Vitest's API surface --
/// `defaultExclude` IS `DEFAULT_EXCLUDE_GLOBS`, which this module already mirrors from
/// `docs/vitest-surface.md` -- but only when the binding really is Vitest's. A project's own
/// `defaultExclude` is a different value, and a name-only check could not tell them apart,
/// which is the exact failure mode this repository keeps re-deriving.
///
/// Measured cost of getting this wrong: one CSS engine writes `exclude: [...defaultExclude, ...]` in
/// the config that governs its whole repository, so an `Unknown` exclude gave **100 of its
/// 104 files** an undetermined globals mode.
#[test]
fn a_spread_of_vitests_own_default_exclude_is_read_but_only_when_imported_from_vitest() {
    let with_vitest_import = |import: &str| {
        let directory = tempfile::tempdir().unwrap();
        write(
            directory.path(),
            "vitest.config.ts",
            &format!(
                "{import}\nexport default defineConfig({{ test: {{ \
                 exclude: [...defaultExclude, '**/scoped/**'] }} }});"
            ),
        );
        resolve_projects(directory.path())
    };

    let set = with_vitest_import("import { defaultExclude, defineConfig } from 'vitest/config'");
    let project = &set.projects[0];
    assert_vitest_exclude_defaults(project);

    // Adversarial shapes the scan must refuse, all from review. Each pairs a LOCAL
    // `defaultExclude` with a later `vitest` import, so a check that lets a clause cross a
    // statement boundary would substitute Vitest's defaults for a project's own value --
    // breaking the "VERIFIED" guarantee this function's doc makes.
    for hostile in [
        // `import` inside an identifier: the scan used to match it and start a clause
        // mid-token.
        // A real exploit, not a hypothetical: with BOTH guards removed this input
        // substitutes Vitest's nine default excludes for a binding imported from
        // `./our-globs`. The scan matches `import` inside `reimport`, so the clause starts
        // mid-token, runs past the shorthand `{ defaultExclude }` and on to the NEXT
        // statement's `from 'vitest/config'` -- name from one statement, specifier from
        // another.
        //
        // Either guard alone stops this one, so removing one and seeing green proves nothing
        // about that guard. They are kept as two because they refuse different shapes: the
        // boundary check rejects a clause that began mid-identifier, the `;`/second-`import`
        // check rejects one that crossed a statement boundary however it started.
        "import { defaultExclude } from './our-globs'\nconst reimport = { defaultExclude }\nimport { defineConfig } from 'vitest/config'",
        // No second import can mask the semicolon refusal: this clause reaches an export's from.
        "import './setup'; const { defaultExclude } = local;\nexport { x } from 'vitest/config'",
    ] {
        let directory = tempfile::tempdir().unwrap();
        write(
            directory.path(),
            "vitest.config.ts",
            &format!(
                "{hostile}\nexport default defineConfig({{ test: {{ \
                 exclude: [...defaultExclude, '**/scoped/**'] }} }});"
            ),
        );
        let hostile_set = resolve_projects(directory.path());
        assert!(
            matches!(hostile_set.projects[0].exclude, GlobPatterns::Unknown { .. }),
            "`defaultExclude` here is the project's own; substituting Vitest's defaults would \
             silently widen what this config excludes. Input:\n{hostile}\nGot: {:?}",
            hostile_set.projects[0].exclude
        );
    }

    /// Retain every shipped default exclusion and the literal sibling pattern.
    fn assert_vitest_exclude_defaults(project: &Project) {
        match &project.exclude {
            GlobPatterns::Known(patterns) => {
                assert!(
                    patterns.iter().any(|p| p == "**/scoped/**"),
                    "the written element survives: {patterns:?}"
                );
                assert!(
                    patterns.len() > 1,
                    "and the spread contributed Vitest's own defaults: {patterns:?}"
                );
                for glob in DEFAULT_EXCLUDE_GLOBS {
                    assert!(
                    patterns.iter().any(|p| p == glob),
                    "`{glob}` is part of Vitest's defaultExclude and must be here: {patterns:?}"
                );
                }
            }
            other => panic!("expected a Known exclude, got {other:?}"),
        }
    }

    // The same spelling bound to something else stays Unknown. Nothing about the array
    // changed -- only where the name came from.
    let local = with_vitest_import(
        "import { defineConfig } from 'vitest/config'\nimport { defaultExclude } from './our-globs'",
    );
    assert!(
        matches!(local.projects[0].exclude, GlobPatterns::Unknown { .. }),
        "a project's own `defaultExclude` is not Vitest's: {:?}",
        local.projects[0].exclude
    );
}
