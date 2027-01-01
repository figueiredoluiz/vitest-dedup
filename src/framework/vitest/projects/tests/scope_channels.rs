//! Existing scope channels contracts, sharing the original fixtures.
use super::*;

/// Verify a referenced project file this scan cannot read becomes an all unknown project.
#[test]
fn a_referenced_project_file_this_scan_cannot_read_becomes_an_all_unknown_project() {
    // Two different ways a referenced config can be unreadable, swept together: no recognized
    // `export default` at all, and a `test` value that is not an object literal. Both have to
    // produce a project rather than nothing, so the files it would have scoped stay uncertain.
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "packages/b/vitest.config.ts",
        "module.exports = { test: { globals: true } };",
    );
    write(
        directory.path(),
        "packages/c/vitest.config.ts",
        "export default defineConfig({ test: sharedTest });",
    );
    write(
        directory.path(),
        "vitest.config.ts",
        "export default defineConfig({ test: { projects: \
         ['packages/b/vitest.config.ts', 'packages/c/vitest.config.ts'] } });",
    );
    let set = resolve_projects(directory.path());
    assert_eq!(set.projects.len(), 2, "{:?}", set.diagnostics);
    for project in &set.projects {
        match &project.globals {
            GlobalsDetection::Unknown { reason } => assert!(
                reason.contains("could not be read as a standalone project configuration"),
                "{reason}"
            ),
            other => panic!("expected Unknown globals, got {other:?}"),
        }
        assert!(matches!(project.include, GlobPatterns::Unknown { .. }));
        assert!(matches!(
            project.benchmark_include,
            GlobPatterns::Unknown { .. }
        ));
    }
}

/// Verify one glob entry expanding past the project cap stops and says so.
#[test]
fn one_glob_entry_expanding_past_the_project_cap_stops_and_says_so() {
    // The cap has to bite inside a single entry's expansion too, not only across entries --
    // and it has to SAY so. `truncated` used to be written only by the per-entry loop, so a
    // config whose single glob entry overflowed reported `has_unresolved_entries` without
    // `truncated`, contradicting that field's own doc and costing `main`'s warning the
    // "(truncated at the project limit)" clause -- the only part of it a reader can act on.
    let directory = tempfile::tempdir().unwrap();
    write_glob_monorepo(directory.path(), MAX_PROJECTS + 5);
    let set = resolve_projects(directory.path());
    assert_eq!(set.projects.len(), MAX_PROJECTS);
    assert!(
        set.has_unresolved_entries,
        "stopping at the cap must not look like a complete answer"
    );
    assert!(
        set.truncated,
        "and the reason must be the project limit, not merely `incomplete`"
    );
}

/// The control: an entry that fits under the cap truncates nothing.
///
/// Without it, the assertion above would hold just as well if `truncated` were set on every
/// glob entry regardless of the cap.
#[test]
fn a_glob_entry_that_fits_under_the_project_cap_is_not_truncated() {
    let directory = tempfile::tempdir().unwrap();
    write_glob_monorepo(directory.path(), 4);
    let set = resolve_projects(directory.path());
    assert_eq!(set.projects.len(), 4);
    assert!(!set.truncated, "nothing was cut short");
    assert!(!set.has_unresolved_entries, "and nothing went unresolved");
}

// --- Legacy `vitest.workspace.*` files ------------------------------------------------------

/// Verify a workspace file this scan cannot read resolves no projects.
#[test]
fn a_workspace_file_this_scan_cannot_read_resolves_no_projects() {
    for (name, source, needle) in [
        (
            "unterminated string",
            "export default defineWorkspace([\n  'packages/*,\n]);",
            "unterminated",
        ),
        (
            "no export default",
            "module.exports = [{ test: { globals: true } }];",
            "no `export default`",
        ),
        (
            "default export is not an array",
            "export default { projects: ['packages/*'] };",
            "not an array literal",
        ),
    ] {
        let directory = tempfile::tempdir().unwrap();
        write(directory.path(), "vitest.workspace.ts", source);
        let set = resolve_projects(directory.path());
        assert_root_config_refused(&set, name, needle);
    }
}

/// Verify a workspace entry whose object literal never closes is reported.
#[test]
fn a_workspace_entry_whose_object_literal_never_closes_is_reported() {
    // Reachable only from a workspace file: the array's own `[ ... ]` matching is independent
    // of brace nesting, so an entry can open a `{` that nothing ever closes while the array
    // around it still parses.
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.workspace.ts",
        "export default [ { name: 'a' ];",
    );
    let set = resolve_projects(directory.path());
    assert_unresolved_with_diagnostic(&set, "starts an object literal that never closes");
    assert!(matches!(
        set.governing_project(&directory.path().join("src/a.test.ts")),
        ProjectGovernance::Unknown { .. }
    ));
}

/// Verify a workspace file declaring more projects than the cap is truncated.
#[test]
fn a_workspace_file_declaring_more_projects_than_the_cap_is_truncated() {
    let directory = tempfile::tempdir().unwrap();
    let mut entries = String::new();
    for index in 0..(MAX_PROJECTS + 5) {
        entries.push_str(&format!("{{ test: {{ name: 'p{index}' }} }},\n"));
    }
    write(
        directory.path(),
        "vitest.workspace.ts",
        &format!("export default defineWorkspace([{entries}]);"),
    );
    let set = resolve_projects(directory.path());
    assert_eq!(set.projects.len(), MAX_PROJECTS);
    assert!(set.truncated);
    assert!(set.has_unresolved_entries);
    assert!(
        set.diagnostics
            .iter()
            .any(|note| note.contains("stopped resolving")),
        "{:?}",
        set.diagnostics
    );
}

// --- String-literal reading -----------------------------------------------------------------

/// Verify read string literal decodes the simple escapes javascript defines.
#[test]
fn read_string_literal_decodes_the_simple_escapes_javascript_defines() {
    for (source, expected) in [
        (r"'a\nb'", "a\nb"),
        (r"'a\tb'", "a\tb"),
        (r"'a\rb'", "a\rb"),
        (r"'a\\b'", "a\\b"),
        (r"'it\'s'", "it's"),
        (r#""say \"hi\"""#, "say \"hi\""),
    ] {
        let chars: Vec<char> = source.chars().collect();
        let len = chars.len();
        assert_eq!(
            read_string_literal(&chars, 0..len).as_deref(),
            Some(expected),
            "{source}"
        );
    }
}

/// Verify read string literal refuses everything that is not one plain literal.
#[test]
fn read_string_literal_refuses_everything_that_is_not_one_plain_literal() {
    // Each of these would, if accepted, hand a *different* glob to the matcher than the config
    // actually names -- the wrong-but-plausible failure this function exists to prevent.
    for (source, why) in [
        ("   ", "nothing but trivia"),
        (r"'abc", "unterminated"),
        (r"'a' + 'b'", "concatenation, not one literal"),
        ("`abc`", "template literal"),
        (r"'\x'", "truncated \\x escape"),
        (r"'\xZZ'", "non-hex digits in an \\x escape"),
        (r"'\u00'", "truncated \\u escape"),
        (r"'\u{}'", "\\u{} with no digits"),
        (r"'\u{110000}'", "codepoint past U+10FFFF"),
        (r"'\u{D800}'", "lone surrogate half"),
    ] {
        let chars: Vec<char> = source.chars().collect();
        let len = chars.len();
        assert_eq!(read_string_literal(&chars, 0..len), None, "{why}: {source}");
    }
}

// --- Extglob translation, continued ---------------------------------------------------------

/// Keep every combination at the cap and refuse both ordinary excess and usize overflow.
#[test]
fn extglob_expansion_count_is_bounded_without_wrapping() {
    let expanded = expand_extglob_optional_groups("?(a)?(b)?(c)?(d)?(e)?(f)run.test.ts").unwrap();
    assert_eq!(expanded.len(), MAX_EXTGLOB_EXPANSIONS);
    assert_eq!(
        expanded
            .iter()
            .collect::<std::collections::HashSet<_>>()
            .len(),
        64
    );
    assert_eq!(expanded.first().unwrap(), "run.test.ts");
    assert_eq!(expanded.last().unwrap(), "abcdefrun.test.ts");
    for count in [7, usize::BITS as usize, 2 * usize::BITS as usize] {
        let pattern = format!("{}run.test.ts", "?(a)".repeat(count));
        let error =
            expand_extglob_optional_groups(&pattern).expect_err("must refuse excess combinations");
        assert!(error.contains(&pattern), "{error}");
        assert!(
            error.contains("concrete alternatives, more than"),
            "{error}"
        );
    }
}

/// Overflow in any discovery channel remains unknown and names the affected field.
#[test]
fn extglob_overflow_is_unknown_in_every_discovery_channel() {
    let pattern = format!("{}run.test.ts", "?(a)".repeat(usize::BITS as usize));
    let directory = tempfile::tempdir().unwrap();
    write(directory.path(), "vitest.config.ts", &format!(
        "export default {{ test: {{ include: ['{pattern}'], exclude: ['{pattern}'], includeSource: ['{pattern}'], benchmark: {{ include: ['{pattern}'], exclude: ['{pattern}'], includeSource: ['{pattern}'] }} }} }};"
    ));
    let set = resolve_projects(directory.path());
    let project = single_project(&set);
    for (field, value) in [
        ("include", &project.include),
        ("exclude", &project.exclude),
        ("includeSource", &project.include_source),
        ("benchmark.include", &project.benchmark_include),
        ("benchmark.exclude", &project.benchmark_exclude),
        ("benchmark.includeSource", &project.benchmark_include_source),
    ] {
        let GlobPatterns::Unknown { reason } = value else {
            panic!("{field}: {value:?}")
        };
        assert!(
            reason.contains(field) && reason.contains(&pattern),
            "{reason}"
        );
    }
}
