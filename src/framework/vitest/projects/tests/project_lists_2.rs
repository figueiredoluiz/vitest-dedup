//! Existing project lists 2 contracts, sharing the original fixtures.
use super::*;

/// Verify benchmark discovery fields follow project inheritance.
#[test]
fn benchmark_discovery_fields_follow_project_inheritance() {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        r#"export default defineConfig({
            test: {
                benchmark: {
                    include: ['perf/**/*.perf.ts'],
                    exclude: ['perf/slow/**'],
                    includeSource: ['src/perf/**/*.ts'],
                },
                projects: [
                    { extends: true, test: { name: 'inherits' } },
                    { extends: false, test: { name: 'defaults' } },
                ],
            },
        });"#,
    );
    let set = resolve_projects(directory.path());
    assert_eq!(set.projects.len(), 2);
    assert_eq!(
        set.projects[0].benchmark_include,
        GlobPatterns::Known(vec!["perf/**/*.perf.ts".to_owned()])
    );
    assert_eq!(
        set.projects[0].benchmark_exclude,
        GlobPatterns::Known(vec!["perf/slow/**".to_owned()])
    );
    assert_eq!(
        set.projects[0].benchmark_include_source,
        GlobPatterns::Known(vec!["src/perf/**/*.ts".to_owned()])
    );
    assert_eq!(
        set.projects[1].benchmark_include,
        default_benchmark_include()
    );
    assert_eq!(
        set.projects[1].benchmark_exclude,
        default_benchmark_exclude()
    );
    assert_eq!(
        set.projects[1].benchmark_include_source,
        GlobPatterns::Known(vec![])
    );
}

/// Verify nonliteral benchmark config is unknown in every discovery channel.
#[test]
fn nonliteral_benchmark_config_is_unknown_in_every_discovery_channel() {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        "export default defineConfig({ test: { benchmark: makeBenchmarkConfig() } });",
    );
    let set = resolve_projects(directory.path());
    let project = &set.projects[0];
    for patterns in [
        &project.benchmark_include,
        &project.benchmark_exclude,
        &project.benchmark_include_source,
    ] {
        assert!(
            matches!(patterns, GlobPatterns::Unknown { reason } if reason.contains("benchmark")),
            "expected benchmark-specific unknown, got {patterns:?}"
        );
    }
}

// -- Extglob translation (a project's own `include`/`exclude`/`includeSource`) -----------

/// Verify expand extglob translates vitests own default include shape.
#[test]
fn expand_extglob_translates_vitests_own_default_include_shape() {
    let expanded = expand_extglob_optional_groups("**/*.{test,spec}.?(c|m)[jt]s?(x)").unwrap();
    for expected in [
        "**/*.{test,spec}.[jt]s",
        "**/*.{test,spec}.[jt]sx",
        "**/*.{test,spec}.c[jt]s",
        "**/*.{test,spec}.c[jt]sx",
        "**/*.{test,spec}.m[jt]s",
        "**/*.{test,spec}.m[jt]sx",
    ] {
        assert!(
            expanded.iter().any(|pattern| pattern == expected),
            "expected {expected} among {expanded:#?}"
        );
    }
    assert_eq!(expanded.len(), 6);
}

/// Verify expand extglob leaves a plain pattern with no extglob syntax untouched.
#[test]
fn expand_extglob_leaves_a_plain_pattern_with_no_extglob_syntax_untouched() {
    assert_eq!(
        expand_extglob_optional_groups("src/**/*.test.ts").unwrap(),
        vec!["src/**/*.test.ts".to_owned()]
    );
}

/// Verify expand extglob rejects unsupported extglob forms by name.
#[test]
fn expand_extglob_rejects_unsupported_extglob_forms_by_name() {
    for (pattern, operator) in [
        ("packages/+(a|b)/**", '+'),
        ("packages/@(a|b)/**", '@'),
        ("packages/!(a|b)/**", '!'),
        ("packages/*(a|b)/**", '*'),
    ] {
        let error = expand_extglob_optional_groups(pattern)
            .expect_err(&format!("{pattern} should be rejected, not guessed at"));
        assert!(
            error.contains(pattern),
            "diagnostic should name the offending pattern: {error}"
        );
        assert!(
            error.contains(&format!("{operator}(")),
            "diagnostic should name the unsupported operator: {error}"
        );
    }
}

/// Verify a projects entry extglob include governs its test file.
#[test]
fn a_projects_entry_extglob_include_governs_its_test_file() {
    // A real observed shape (found via a 3-test drop on the corpus): the `runtime` project's
    // own `include` spells out Vitest's default include shape literally, extglob and all.
    // `globset::Glob::new` accepts it without error and then matches nothing -- silently, so
    // the file falls through to `Unknown` governance and its ambient tests are never
    // extracted. This must resolve to `Governed`, not silently discover nothing.
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        r#"export default defineConfig({
            test: {
                globals: true,
                projects: [
                    {
                        test: {
                            name: 'runtime',
                            include: ['test-dom/**/*.{test,spec}.?(c|m)[jt]s?(x)'],
                        },
                    },
                ],
            },
        });"#,
    );
    let set = resolve_projects(directory.path());
    let file = directory.path().join("test-dom/runtime-dom.test.ts");
    match set.governing_project(&file) {
        ProjectGovernance::Governed(project) => {
            assert_eq!(project.name.as_deref(), Some("runtime"));
            assert!(matches!(project.globals, GlobalsDetection::Enabled { .. }));
        }
        other => panic!("expected Governed(runtime), got {other:?}"),
    }
}
