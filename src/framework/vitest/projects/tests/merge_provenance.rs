//! Existing merge provenance contracts, sharing the original fixtures.
use super::*;

/// Verify merge base prefers the exact imported path.
#[test]
fn summary_merge_base_prefers_the_exact_imported_path() {
    let directory = review_fixture(
        "preset.js",
        "export default { test: { globals: false, name: 'exact-base' } };",
    );
    write(
        directory.path(),
        "preset.js.ts",
        "export default { test: { globals: true, name: 'suffix-base' } };",
    );
    write(directory.path(), "merged.ts", "import { mergeConfig } from 'vitest/config'; import base from './preset.js'; export default mergeConfig(base, {});");
    let (name, fields) = resolve_standalone_config(&directory.path().join("merged.ts")).unwrap();
    assert_eq!(name.as_deref(), Some("exact-base"));
    assert!(matches!(fields.globals, GlobalsDetection::Disabled { .. }));
}

/// Verify glob import requires the package root.
#[test]
fn summary_glob_import_requires_the_package_root() {
    let directory = review_fixture(
        "pkg/a/vitest.config.ts",
        "export default { test: { globals: true } }",
    );
    for (package, resolved) in [("glob", true), ("glob/join", false)] {
        write(directory.path(), "vitest.config.ts", &format!("import {{ glob }} from '{package}'; export default {{ test: {{ projects: glob.sync('./pkg/*') }} }};"));
        let set = resolve_projects(directory.path());
        assert_eq!(set.projects.len(), usize::from(resolved), "{package}");
        assert_eq!(set.has_unresolved_entries, !resolved, "{package}");
        if resolved {
            assert!(matches!(
                single_project(&set).globals,
                GlobalsDetection::Enabled { .. }
            ));
        }
    }
}

/// Verify merge literal base is refused.
#[test]
fn followup_merge_literal_base_is_refused() {
    let directory = review_fixture("merged.ts", "import { mergeConfig } from 'vitest/config'; export default mergeConfig({ test: { globals: false } }, { test: { globals: true } });");
    assert!(resolve_standalone_config(&directory.path().join("merged.ts")).is_none());
}

/// Verify merge override requires a complete verified literal.
#[test]
fn followup_merge_override_requires_a_complete_verified_literal() {
    let directory = review_fixture("base.ts", "export default { test: { globals: false } }");
    for value in [
        "makeDynamic({ test: { globals: true } })",
        "helpers.defineProject({ test: { globals: true } })",
        "defineProject({ test: { globals: true } })",
        "{ test: { globals: true } } || other",
        "defineProject({ test: { globals: true } }) || other",
        "defineProject({ test: { globals: true } }, other)",
    ] {
        write(directory.path(), "merged.ts", &format!("import {{ mergeConfig }} from 'vitest/config'; import base from './base'; export default mergeConfig(base, {value});"));
        assert!(
            resolve_standalone_config(&directory.path().join("merged.ts")).is_none(),
            "{value}"
        );
    }
}

/// Verify merge wrapper provenance and export boundaries.
#[test]
fn followup_merge_wrapper_provenance_and_export_boundaries() {
    let directory = review_fixture(
        "base.ts",
        "export default { test: { globals: false, name: 'base-name' } }",
    );
    for (header, expression, accepted) in [
        ("import { defineConfig } from 'vitest/config';", "mergeConfig(base, defineConfig({ test: { globals: true } }))", true),
        ("import { defineConfig } from 'vite';", "mergeConfig(base, defineConfig({ test: { globals: true } }))", true),
        ("import { defineConfig } from './helpers';", "mergeConfig(base, defineConfig({ test: { globals: true } }))", false),
        ("import { defineConfig } from 'vitest/config';", "mergeConfig(base, defineConfig(() => ({ test: { globals: true } })))", false),
        ("import { defineConfig } from 'vitest/config';", "mergeConfig(base, defineConfig({ test: { globals: true } }) || other)", false),
        ("import { defineProject } from 'vitest/config';", "mergeConfig(base, defineProject({ test: { globals: true } }))", true),
        ("import { defineProject } from 'vitest';", "mergeConfig(base, defineProject(/* before */ { test: { globals: true } } /* after */))", true),
        ("import { defineProject } from './helpers';", "mergeConfig(base, defineProject({ test: { globals: true } }))", false),
        ("import type { defineProject } from 'vitest/config';", "mergeConfig(base, defineProject({ test: { globals: true } }))", false),
        ("import { other as defineProject } from 'vitest/config';", "mergeConfig(base, defineProject({ test: { globals: true } }))", false),
        ("import { defineProject } from 'vitest/config';", "mergeConfig(base, defineProject({ test: { globals: true } }) || other)", false),
        ("", "mergeConfig(base, { test: { globals: true } }) || other", false),
        ("", "mergeConfig(base, { test: { globals: true } }).test", false),
    ] {
        write(directory.path(), "merged.ts", &format!("import {{ mergeConfig }} from 'vitest/config'; import base from './base'; {header} export default {expression};"));
        let result = resolve_standalone_config(&directory.path().join("merged.ts"));
        assert_eq!(result.is_some(), accepted, "{header} {expression}");
        if let Some((name, fields)) = result {
            assert_eq!(name.as_deref(), Some("base-name"));
            assert!(matches!(fields.globals, GlobalsDetection::Enabled { .. }));
        }
    }
}

/// Verify merge name inherits and own name wins.
#[test]
fn followup_merge_name_inherits_and_own_name_wins() {
    let directory = review_fixture(
        "base.ts",
        "export default { test: { globals: false, name: 'base-name' } }",
    );
    for (value, expected) in [
        ("{ test: {} }", Some("base-name")),
        ("{}", Some("base-name")),
        ("{ test: { name: 'own-name' } }", Some("own-name")),
        ("{ test: { name: dynamicName } }", None),
    ] {
        write(directory.path(), "merged.ts", &format!("import {{ mergeConfig }} from 'vitest/config'; import base from './base'; export default mergeConfig(base, {value});"));
        let (name, _) = resolve_standalone_config(&directory.path().join("merged.ts")).unwrap();
        assert_eq!(name.as_deref(), expected, "{value}");
    }
}

/// Verify unicode before imports preserves glob and merge resolution.
#[test]
fn review_unicode_before_imports_preserves_glob_and_merge_resolution() {
    let directory = review_fixture("base.ts", "export default { test: { globals: true } }");
    let prefix = format!("// {}\n", "日本🙂".repeat(80));
    for source in [
        "import { glob } from 'glob'\nexport default { test: { projects: glob.sync('./pkg/*') } }",
        "import { glob } from 'glob'\nconst entries = glob.sync('./pkg/*');\nexport default { test: { projects: entries } }",
    ] {
        write(directory.path(), "vitest.config.ts", &format!("{prefix}{source}"));
        write(directory.path(), "pkg/a/vitest.config.ts", &format!("{prefix}import {{ mergeConfig }} from 'vitest/config'\nimport base from '../../base'\nexport default mergeConfig(base, {{ test: {{}} }})"));
        let set = resolve_projects(directory.path());
        let project = single_project(&set);
        assert!(matches!(project.globals, GlobalsDetection::Enabled { .. }));
        assert!(!set.has_unresolved_entries, "{:?}", set.diagnostics);
    }
}

/// Verify merge config accepts vite and vitest exports.
#[test]
fn review_merge_config_accepts_vite_and_vitest_exports() {
    let directory = review_fixture("base.ts", "export default { test: { globals: true } }");
    for package in ["vitest/config", "vitest", "vite"] {
        write(directory.path(), "merged.ts", &format!("import {{ mergeConfig }} from '{package}'; import base from './base'; export default mergeConfig(base, {{}});"));
        let result = resolve_standalone_config(&directory.path().join("merged.ts"));
        assert!(
            matches!(
                result,
                Some((
                    _,
                    EffectiveTestFields {
                        globals: GlobalsDetection::Enabled { .. },
                        ..
                    }
                ))
            ),
            "{package}"
        );
    }
}

/// Verify merge config requires a verified import.
#[test]
fn review_merge_config_requires_a_verified_import() {
    let directory = review_fixture("base.ts", "export default { test: { globals: true } }");
    for header in [
        "",
        "import { mergeConfig } from './other'\n",
        "import type { mergeConfig } from 'vitest/config'\n",
        "import { other as mergeConfig } from 'vitest/config'\n",
        "// import { mergeConfig } from 'vitest/config'\n",
        "function mergeConfig(a, b) { return {} }\n",
    ] {
        write(
            directory.path(),
            "vitest.config.ts",
            "export default { test: { projects: ['./pkg'] } }",
        );
        write(directory.path(), "pkg/vitest.config.ts", &format!("{header}import base from '../base'\nexport default mergeConfig(base, {{ test: {{ globals: true }} }})"));
        let set = resolve_projects(directory.path());
        assert!(
            matches!(
                single_project(&set).globals,
                GlobalsDetection::Unknown { .. }
            ),
            "{header}"
        );
    }
}

/// Verify const hop requires an earlier top level binding.
#[test]
fn review_const_hop_requires_an_earlier_top_level_binding() {
    let directory = review_fixture("pkg/a/vitest.config.ts", "export default { test: {} }");
    for expression in [
        "export default { test: { projects: entries } };\nconst entries = glob.sync('./pkg/*');",
        "function f() { const entries = glob.sync('./pkg/*'); }\nexport default { test: { projects: entries } };",
        "const entries = glob.sync('./pkg/*');\nexport default { test: { projects: entries || [] } };",
    ] {
        write(directory.path(), "vitest.config.ts", &format!("import {{ glob }} from 'glob'\n{expression}"));
        let set = resolve_projects(directory.path());
        assert!(set.has_unresolved_entries, "{expression}");
    }
}

/// Verify glob call must be the complete value.
#[test]
fn review_glob_call_must_be_the_complete_value() {
    let directory = review_fixture("pkg/a/vitest.config.ts", "export default { test: {} }");
    for suffix in [" ? [] : other", ".map(x => x)", " || []", " + []"] {
        for expression in [format!("export default {{ test: {{ projects: glob.sync('./pkg/*'){suffix} }} }}"), format!("const entries = glob.sync('./pkg/*'){suffix};\nexport default {{ test: {{ projects: entries }} }}")] {
            write(directory.path(), "vitest.config.ts", &format!("import {{ glob }} from 'glob'\n{expression}"));
            let set = resolve_projects(directory.path());
            assert!(set.has_unresolved_entries, "{expression}");
        }
    }
}

/// Verify merge cycles and empty overrides.
#[test]
fn review_merge_cycles_and_empty_overrides() {
    let directory = tempfile::tempdir().unwrap();
    write(directory.path(), "a.ts", "import { mergeConfig } from 'vitest/config'\nimport base from './b'\nexport default mergeConfig(base, {})");
    write(directory.path(), "b.ts", "import { mergeConfig } from 'vitest/config'\nimport base from './a'\nexport default mergeConfig(base, {})");
    assert!(resolve_standalone_config(&directory.path().join("a.ts")).is_none());
    write(
        directory.path(),
        "b.ts",
        "export default { test: { globals: true } }",
    );
    let (_, fields) = resolve_standalone_config(&directory.path().join("a.ts")).unwrap();
    assert!(matches!(fields.globals, GlobalsDetection::Enabled { .. }));
    write(directory.path(), "a.ts", "import { mergeConfig } from 'vitest/config'\nimport base from './missing'\nexport default mergeConfig(base, { test: { globals: true } })");
    let (_, fields) = resolve_standalone_config(&directory.path().join("a.ts")).unwrap();
    assert!(matches!(fields.globals, GlobalsDetection::Enabled { .. }));
    assert!(matches!(fields.include, GlobPatterns::Unknown { .. }));
}

/// Verify glob budget exhaustion reports truncation.
#[test]
fn review_glob_budget_exhaustion_reports_truncation() {
    let directory = tempfile::tempdir().unwrap();
    let set = resolve_with_spent_budget(
        directory.path(),
        "import { glob } from 'glob'\nexport default { test: { projects: glob.sync('./pkg/*') } }",
        MAX_GLOB_WALK_ENTRIES,
    );
    assert!(set.has_unresolved_entries);
    assert!(set.truncated);
}
