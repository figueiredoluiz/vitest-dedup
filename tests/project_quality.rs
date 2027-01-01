//! Public project-resolution boundaries retain their exact accepted neighbour.

use vitest_dedup::framework::vitest::config::GlobalsDetection;
use vitest_dedup::framework::vitest::projects::{resolve_projects, MAX_PROJECTS};
use vitest_dedup::framework::vitest::projects::{GlobPatterns, ProjectGovernance};

/// A verified defaultInclude spread retains both defaults and a literal sibling pattern.
#[test]
fn default_include_spreads_require_the_real_export_and_retain_literal_siblings() {
    for (module, known) in [("vitest/config", true), ("./untrusted", false)] {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        std::fs::write(root.join("vitest.config.ts"), format!(
            "import {{ defaultInclude }} from '{module}'; export default {{ test: {{ include: [...defaultInclude, 'extras/*.ts'], exclude: [] }} }};"
        )).unwrap();
        let set = resolve_projects(root);
        assert!(set.config_found);
        assert_eq!(set.projects.len(), 1);
        let project = &set.projects[0];
        assert_eq!(matches!(project.include, GlobPatterns::Known(_)), known);
        if known {
            assert!(matches!(
                set.governing_project(&root.join("src/a.test.ts")),
                ProjectGovernance::Governed(_)
            ));
            assert!(matches!(
                set.governing_project(&root.join("extras/a.ts")),
                ProjectGovernance::Governed(_)
            ));
            assert!(matches!(
                set.governing_project(&root.join("src/ordinary.ts")),
                ProjectGovernance::NotIncluded
            ));
        } else {
            assert!(matches!(
                set.governing_project(&root.join("src/a.test.ts")),
                ProjectGovernance::Unknown { .. }
            ));
        }
    }
}

/// Generate distinct inline projects so a count cannot collapse through deduplication.
fn inline_projects(count: usize) -> String {
    let entries = (0..count)
        .map(|index| format!("{{ test: {{ name: 'project-{index}' }} }}"))
        .collect::<Vec<_>>()
        .join(",");
    format!("export default {{ test: {{ projects: [{entries}] }} }};")
}

/// The public cap is inclusive: only the next project makes the result truncated.
#[test]
fn the_exact_project_cap_is_complete_and_the_next_entry_is_truncated() {
    for (count, truncated) in [(2, false), (MAX_PROJECTS, false), (MAX_PROJECTS + 1, true)] {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(
            directory.path().join("vitest.config.ts"),
            inline_projects(count),
        )
        .unwrap();
        let set = resolve_projects(directory.path());
        assert!(set.config_found);
        assert_eq!(set.projects.len(), count.min(MAX_PROJECTS));
        assert_eq!(set.truncated, truncated, "{count}: {:?}", set.diagnostics);
        assert_eq!(set.projects[0].name.as_deref(), Some("project-0"));
        assert_eq!(
            set.projects.last().unwrap().name.as_deref(),
            Some(format!("project-{}", count.min(MAX_PROJECTS) - 1).as_str())
        );
    }
}

/// The computed glob route shares the same inclusive project limit as a literal array.
#[test]
fn glob_projects_keep_the_exact_cap_and_report_the_first_omitted_entry() {
    for (count, truncated) in [(MAX_PROJECTS, false), (MAX_PROJECTS + 1, true)] {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        std::fs::write(root.join("vitest.config.ts"),
            "import { glob } from 'glob'; export default { test: { projects: glob.sync('project-*.config.ts') } };").unwrap();
        for index in 0..count {
            std::fs::write(
                root.join(format!("project-{index:03}.config.ts")),
                format!("export default {{ test: {{ name: 'project-{index}', globals: true }} }};"),
            )
            .unwrap();
        }
        let set = resolve_projects(root);
        assert!(set.config_found, "{set:?}");
        assert_eq!(
            (set.projects.len(), set.truncated),
            (MAX_PROJECTS, truncated)
        );
        assert_eq!(set.has_unresolved_entries, truncated, "{set:?}");
        let names: std::collections::BTreeSet<_> = set
            .projects
            .iter()
            .map(|project| project.name.as_deref().unwrap())
            .collect();
        assert_eq!(names.len(), MAX_PROJECTS);
        assert!(names.contains("project-0"));
        assert!(names.contains("project-255"));
        assert!(!names.contains("project-256"));
        if truncated {
            assert!(
                set.diagnostics
                    .iter()
                    .any(|message| message.contains("256-project cap")),
                "{:?}",
                set.diagnostics
            );
        }
    }
}

/// Build a config chain with exactly `count` files, including the entry config.
fn merge_chain(root: &std::path::Path, count: usize) {
    for index in 0..count {
        let name = if index == 0 {
            "vitest.config.ts".to_owned()
        } else {
            format!("config{index}.ts")
        };
        let source = if index + 1 == count {
            "export default { test: { globals: true } };".to_owned()
        } else {
            format!("import {{ mergeConfig }} from 'vitest/config'; import base from './config{}'; export default mergeConfig(base, {{ test: {{}} }});", index + 1)
        };
        std::fs::write(root.join(name), source).unwrap();
    }
}

/// Config depth counts the root file; the 32nd file is accepted and the 33rd is not.
#[test]
fn merge_chain_keeps_both_accepted_neighbours_of_the_depth_refusal() {
    for (count, accepted) in [(31, true), (32, true), (33, false)] {
        let directory = tempfile::tempdir().unwrap();
        merge_chain(directory.path(), count);
        let set = resolve_projects(directory.path());
        assert!(set.config_found);
        if accepted {
            assert_eq!(set.projects.len(), 1, "{count}: {set:?}");
            assert!(matches!(
                set.projects[0].globals,
                GlobalsDetection::Enabled { .. }
            ));
            assert!(!set.has_unresolved_entries);
        } else {
            assert_eq!(set.projects.len(), 0, "{count}: {set:?}");
            assert!(set.has_unresolved_entries);
            assert!(matches!(
                set.governing_project(&directory.path().join("a.test.ts")),
                ProjectGovernance::Unknown { .. }
            ));
        }
    }
}

/// Opposite scalar values make precedence observable in both directions.
#[test]
fn merge_override_wins_over_an_opposite_base_scalar() {
    for enabled in [true, false] {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        std::fs::write(
            root.join("base.ts"),
            format!("export default {{ test: {{ globals: {} }} }};", !enabled),
        )
        .unwrap();
        std::fs::write(root.join("vitest.config.ts"), format!("import {{ mergeConfig }} from 'vitest/config'; import base from './base'; export default mergeConfig(base, {{ test: {{ globals: {enabled} }} }});")).unwrap();
        let set = resolve_projects(root);
        assert_eq!(set.projects.len(), 1);
        assert_eq!(
            matches!(set.projects[0].globals, GlobalsDetection::Enabled { .. }),
            enabled
        );
        assert_eq!(
            matches!(set.projects[0].globals, GlobalsDetection::Disabled { .. }),
            !enabled
        );
    }
}

/// Unreadable discovery channels remain uncertainty, including a typecheck-only uncertainty.
#[test]
fn unknown_typecheck_admission_and_combined_channels_keep_their_reasons() {
    for (fields, fragments) in [
        ("include: [], benchmark: { include: [] }, typecheck: { enabled: process.env.TYPES }", vec!["typecheck"]),
        ("include: process.env.TESTS, benchmark: { include: process.env.BENCHES }, typecheck: { enabled: process.env.TYPES }", vec!["include", "benchmark", "typecheck"]),
    ] {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        std::fs::write(root.join("vitest.config.ts"), format!("export default {{ test: {{ {fields} }} }};")).unwrap();
        let set = resolve_projects(root);
        assert_eq!(set.projects.len(), 1);
        let ProjectGovernance::Unknown { reason } = set.governing_project(&root.join("a.test-d.ts")) else {
            panic!("expected uncertain governance: {set:?}");
        };
        for fragment in fragments {
            assert!(reason.contains(fragment), "{fragment}: {reason}");
        }
    }
}
