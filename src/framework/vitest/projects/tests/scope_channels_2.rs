//! Existing scope channels 2 contracts, sharing the original fixtures.
use super::*;

/// Verify expand extglob rejects group shapes it cannot translate soundly.
#[test]
fn expand_extglob_rejects_group_shapes_it_cannot_translate_soundly() {
    // Four different ways a `?(...)` group can be untranslatable. Each has to be an `Err`
    // naming the pattern, never a partial expansion: a half-translated glob still compiles
    // and then matches the wrong set of files, which is indistinguishable from a project that
    // genuinely has no tests there.
    for (pattern, needle) in [
        ("packages/?(a|b/**", "never reaches a"),
        ("packages/?(a|?(b))/**", "nested extglob group"),
        ("packages/?(a|)/**", "empty alternative"),
        (
            "?(a|b)?(c|d)?(e|f)?(g|h)?(i|j)",
            "concrete alternatives, more than",
        ),
    ] {
        let error = expand_extglob_optional_groups(pattern)
            .expect_err(&format!("{pattern} should be rejected, not guessed at"));
        assert!(
            error.contains(pattern),
            "diagnostic should name the offending pattern: {error}"
        );
        assert!(
            error.contains(needle),
            "diagnostic should say why (`{needle}`): {error}"
        );
    }
}

/// Verify expand extglob leaves an introducer that starts no group untouched.
#[test]
fn expand_extglob_leaves_an_introducer_that_starts_no_group_untouched() {
    // `?` here is an ordinary single-character wildcard and the parentheses are literal: there
    // is no `?(`/`+(`/`@(` sequence anywhere, so the pattern must come back byte-for-byte
    // rather than being rewritten or refused.
    assert_eq!(
        expand_extglob_optional_groups("src/(fixtures)/a?.test.ts").unwrap(),
        vec!["src/(fixtures)/a?.test.ts".to_owned()]
    );
}

// --- Arms no configuration file can reach, pinned by direct calls ---------------------------

/// Verify an unclosed benchmark object makes every benchmark channel unknown.
#[test]
fn an_unclosed_benchmark_object_makes_every_benchmark_channel_unknown() {
    // Called directly: `benchmark: {` is only ever looked at inside a `test: { ... }` whose
    // own closing brace has already been matched, and that same brace closes the inner one
    // too -- so no config file can produce this. The arm still has to fail closed on all
    // three channels rather than leave any of them looking like a Vitest default.
    let masked: Vec<char> = "benchmark: {".chars().collect();
    let original = masked.clone();
    let len = masked.len();
    let (include, exclude, include_source) = read_benchmark_fields(&masked, &original, 0..len);
    for channel in [include, exclude, include_source] {
        match channel {
            Some(GlobPatterns::Unknown { reason }) => {
                assert!(reason.contains("never reaches a matching `}`"), "{reason}");
            }
            other => panic!("expected Unknown for an unclosed `benchmark`, got {other:?}"),
        }
    }
}

/// Verify inheriting with no base configuration resolves every field to unknown.
#[test]
fn inheriting_with_no_base_configuration_resolves_every_field_to_unknown() {
    // Also unreachable from `resolve_projects`: the only call site that passes
    // `ExtendsMode::Inherit` always has a base to hand it. The arm is this module's
    // fail-closed floor, and what it must not do is quietly substitute Vitest's defaults --
    // an `include` silently defaulted here would scope a project to files its real config
    // never claimed.
    let config = Path::new("/repo/vitest.config.ts");
    let effective = resolve_effective(&RawTestFields::empty(), &ExtendsMode::Inherit, None, config);
    match &effective.globals {
        GlobalsDetection::Unknown { reason } => {
            assert!(reason.contains("no base configuration"), "{reason}");
        }
        other => panic!("expected Unknown globals, got {other:?}"),
    }
    for (field, patterns) in [
        ("include", &effective.include),
        ("exclude", &effective.exclude),
        ("includeSource", &effective.include_source),
        ("benchmark.include", &effective.benchmark_include),
        ("benchmark.exclude", &effective.benchmark_exclude),
        (
            "benchmark.includeSource",
            &effective.benchmark_include_source,
        ),
    ] {
        match patterns {
            GlobPatterns::Unknown { reason } => assert!(
                reason.contains(&format!("`test.{field}`")),
                "{field}: {reason}"
            ),
            other => panic!("expected Unknown {field}, got {other:?}"),
        }
    }
}

/// Verify a projects glob globset refuses to compile matches nothing and is reported.
#[test]
fn a_projects_glob_globset_refuses_to_compile_matches_nothing_and_is_reported() {
    // `looks_like_glob` accepts the `[`, `globset` then refuses to compile it. Expanding to
    // nothing is the only sound answer -- but it has to be a *reported* nothing, or a typo in
    // a `test.projects` entry silently removes a whole package from discovery while the run
    // still looks clean.
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        "export default defineConfig({ test: { projects: ['packages/['] } });",
    );
    let set = resolve_projects(directory.path());
    assert_unresolved_with_diagnostic(&set, "matched no project configuration file");
}

// ---------------------------------------------------------------------------------------------
// Rows specified by the 2026-09-27 tests-implementation plan (S1/S2/S3 blocks)
// ---------------------------------------------------------------------------------------------

/// R14 (S1): the one-character repro. A leading `./` in an include glob must match the same
/// files as the same glob without it -- before the fix it matched nothing, costing one
/// scanned repository all 30 of its test files. Pins both directions: `./pkg/**` reaches the
/// file, and the pattern still does not reach files outside it.
#[test]
fn a_leading_dot_slash_in_an_include_glob_matches_the_same_files_as_without() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "pkg/api.spec.ts",
        "import { it } from 'vitest'; it('works', () => {});\n",
    );
    write(
        dir.path(),
        "vitest.config.ts",
        "export default defineConfig({ test: { include: ['./pkg/**/*.spec.ts'] } });",
    );
    let set = resolve_projects(dir.path());
    let project = &set.projects[0];
    assert_file_match(
        project,
        &dir.path().join("pkg/api.spec.ts"),
        FileMatch::Yes,
        "the ./-prefixed glob must reach the file the bare glob reaches",
    );
    assert_file_match(
        project,
        &dir.path().join("elsewhere.spec.ts"),
        FileMatch::No,
        "and it must not widen beyond what the bare glob matches",
    );
}
