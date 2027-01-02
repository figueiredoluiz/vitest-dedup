//! Existing glob shapes contracts, sharing the original fixtures.
use super::*;

/// Verify an unsupported extglob form in a projects include marks it unknown with a
/// diagnostic.
#[test]
fn an_unsupported_extglob_form_in_a_projects_include_marks_it_unknown_with_a_diagnostic() {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        r#"export default defineConfig({
            test: { include: ['packages/+(a|b)/**/*.test.ts'] },
        });"#,
    );
    let set = resolve_projects(directory.path());
    let reason = unknown_include_reason(&set);
    assert!(
        reason.contains("+(a|b)"),
        "diagnostic should name the offending pattern: {reason}"
    );
    // Falls back to the built-in defaults rather than matching nothing, mirroring how
    // `discovery.rs` treats any other `Unknown` project `include`.
    let file = directory.path().join("packages/a/x.test.ts");
    assert!(matches!(
        set.governing_project(&file),
        ProjectGovernance::Unknown { .. }
    ));
}

// --- an unresolved entry can still out-rank a known match. -------

/// Verify unresolved entry declared after a matching project forces unknown.
#[test]
fn unresolved_entry_declared_after_a_matching_project_forces_unknown() {
    // `missing-project-dir/*` never resolves to anything, so it is exactly the kind of
    // unresolved `test.projects` entry that -- because it is declared *after* the project that
    // otherwise matches -- could itself have matched and won under "later occurrence wins".
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        r#"export default defineConfig({
            test: {
                projects: [
                    { test: { name: 'known', include: ['shared/**/*.test.ts'] } },
                    'missing-project-dir/*',
                ],
            },
        });"#,
    );
    let set = resolve_projects(directory.path());
    assert!(set.has_unresolved_entries);
    let file = directory.path().join("shared/a.test.ts");
    match set.governing_project(&file) {
        ProjectGovernance::Unknown { .. } => {}
        other => panic!(
            "a later unresolved entry could have matched and won; expected Unknown, got \
             {other:?}"
        ),
    }
}

/// Verify unresolved entry declared before a matching project still governs.
#[test]
fn unresolved_entry_declared_before_a_matching_project_still_governs() {
    // The same unresolved entry, but declared *before* the known match this time: "later
    // occurrence wins" already settled in the known project's favor regardless of what that
    // earlier, unresolved entry was, so this must not be over-corrected into `Unknown` too.
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        r#"export default defineConfig({
            test: {
                projects: [
                    'missing-project-dir/*',
                    { test: { name: 'known', include: ['shared/**/*.test.ts'] } },
                ],
            },
        });"#,
    );
    let set = resolve_projects(directory.path());
    assert!(set.has_unresolved_entries);
    let file = directory.path().join("shared/a.test.ts");
    match set.governing_project(&file) {
        ProjectGovernance::Governed(project) => {
            assert_eq!(project.name.as_deref(), Some("known"));
        }
        other => panic!(
            "the unresolved entry is declared before the match it cannot out-rank; expected \
             Governed, got {other:?}"
        ),
    }
}

// --- escapes must be decoded correctly or refused, never mangled. -

/// Verify read string literal decodes unicode and hex escapes like javascript.
#[test]
fn read_string_literal_decodes_unicode_and_hex_escapes_like_javascript() {
    // `\u0074` is JavaScript's escape for `t`. The decoded value must equal what a JS engine
    // would actually produce -- `tests/**/*.ts` -- not the mangled `u0074ests/**/*.ts` an
    // earlier version of this scan produced by reducing `\u0074` to a bare `u`.
    let source: Vec<char> = "'\\u0074ests/**/*.ts'".chars().collect();
    let len = source.len();
    assert_eq!(
        read_string_literal(&source, 0..len).as_deref(),
        Some("tests/**/*.ts")
    );

    // `\x41` and the `\u{...}` code-point form both decode to `A` (U+0041), same as JavaScript.
    let source: Vec<char> = "'\\x41-\\u{41}'".chars().collect();
    let len = source.len();
    assert_eq!(read_string_literal(&source, 0..len).as_deref(), Some("A-A"));
}

/// Verify read string literal rejects an escape it does not decode instead of mangling it.
#[test]
fn read_string_literal_rejects_an_escape_it_does_not_decode_instead_of_mangling_it() {
    // `\v` (vertical tab) is a real JavaScript escape this scan does not translate. The earlier
    // behavior silently dropped the backslash, turning `\v` into the literal letter `v` -- a
    // different, still valid-looking string instead of a refusal. It must return `None`.
    let source: Vec<char> = "'foo\\vbar'".chars().collect();
    let len = source.len();
    assert_eq!(read_string_literal(&source, 0..len), None);
}

/// Verify read string literal refuses legacy octal rather than decoding its leading zero.
#[test]
fn read_string_literal_refuses_legacy_octal_rather_than_decoding_its_leading_zero() {
    // `\0` is NUL, but only when no digit follows. `\01` is a legacy *octal* escape that
    // JavaScript reads as U+0001 -- decoding the `0` in isolation would yield NUL followed by
    // a literal `1`, a different string that still looks plausible. Refuse the literal.
    let source: Vec<char> = "'a\\01b'".chars().collect();
    let len = source.len();
    assert_eq!(read_string_literal(&source, 0..len), None);

    // The unambiguous form still decodes: `\0` with a non-digit after it is genuinely NUL.
    let source: Vec<char> = "'a\\0b'".chars().collect();
    let len = source.len();
    assert_eq!(
        read_string_literal(&source, 0..len).as_deref(),
        Some("a\0b")
    );
}

/// Verify an undecodable escape in a projects include is unknown not mangled.
#[test]
fn an_undecodable_escape_in_a_projects_include_is_unknown_not_mangled() {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        r#"export default defineConfig({
            test: { include: ['tests/\vfoo/**/*.ts'] },
        });"#,
    );
    let set = resolve_projects(directory.path());
    let reason = unknown_include_reason(&set);
    assert!(
        reason.contains("not a plain quoted string literal"),
        "unexpected reason: {reason}"
    );
}

// --- a projects entry matching nothing must set the flag. --------

/// Verify a literal projects entry matching no config file sets has unresolved entries.
#[test]
fn a_literal_projects_entry_matching_no_config_file_sets_has_unresolved_entries() {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        r#"export default defineConfig({
            test: { projects: ['packages/does-not-exist'] },
        });"#,
    );
    let set = resolve_projects(directory.path());
    assert!(set.projects.is_empty());
    assert!(
        set.has_unresolved_entries,
        "a `test.projects` entry matching no config file must not look fully resolved"
    );
    // The caller-visible effect: a file discovery would otherwise have scoped under this
    // (silently skipped) entry must not be reported as confidently `NotIncluded`.
    let file = directory.path().join("elsewhere/a.test.ts");
    assert!(matches!(
        set.governing_project(&file),
        ProjectGovernance::Unknown { .. }
    ));
}

/// Verify globals for answers from the governing project and refuses for an unmatched file.
#[test]
fn globals_for_answers_from_the_governing_project_and_refuses_for_an_unmatched_file() {
    // The two halves of the contract in one place: a governed file gets its project's answer
    // verbatim, and a file no project includes gets `Unknown` -- never `Disabled`, which a
    // caller would read as "a real Vitest test file that happens not to use ambient globals"
    // and analyze anyway.
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        "export default defineConfig({ test: { globals: true, include: ['src/**/*.test.ts'] } });",
    );
    let set = resolve_projects(directory.path());
    assert!(matches!(
        set.globals_for(&directory.path().join("src/a.test.ts")),
        GlobalsDetection::Enabled { .. }
    ));
    match set.globals_for(&directory.path().join("e2e/a.cy.ts")) {
        GlobalsDetection::Unknown { reason } => {
            assert!(
                reason.contains("not matched by any resolved project"),
                "{reason}"
            );
        }
        other => panic!("expected Unknown for an unmatched file, got {other:?}"),
    }
}

/// Verify governed globals for keeps not included separate from a known answer.
#[test]
fn governed_globals_for_keeps_not_included_separate_from_a_known_answer() {
    // `globals_for` collapses "no project governs this file" into the same `Unknown` as "the
    // answer could not be determined". `governed_globals_for` must not: a caller uses the
    // first to fall back to its repository-wide setting and the second to fail closed.
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        "export default defineConfig({ test: { globals: true, include: ['src/**/*.test.ts'] } });",
    );
    let set = resolve_projects(directory.path());
    assert_eq!(
        set.governed_globals_for(&directory.path().join("src/a.test.ts")),
        GovernedGlobals::Enabled
    );
    assert_eq!(
        set.governed_globals_for(&directory.path().join("e2e/a.cy.ts")),
        GovernedGlobals::NotIncluded
    );

    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        "export default defineConfig({ test: { globals: false, include: ['src/**/*.test.ts'] } });",
    );
    let set = resolve_projects(directory.path());
    assert_eq!(
        set.governed_globals_for(&directory.path().join("src/a.test.ts")),
        GovernedGlobals::Disabled
    );
}
