//! Comparison scopes retain inherited configuration and refuse unreadable overrides.
use super::*;

/// Write a verified merge whose base and override remain independently observable.
fn merged_scope(root: &Path, fields: &str, header: &str) -> Result<Option<String>, String> {
    write(
        root,
        "merged.ts",
        &format!(
            "import {{ mergeConfig }} from 'vitest/config'; import base from './base'; \
             {header} export default mergeConfig(base, {{ {fields} }});"
        ),
    );
    resolved_config_test_scope_within(root, &root.join("merged.ts"))
}

/// Nullish overrides retain a real base scope; a pair of absent scopes remains absent.
#[test]
fn nullish_overrides_preserve_the_base_scope_and_its_identity() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let mut scopes = Vec::new();
    for body in [None, Some(" globals: true "), Some(" globals: false ")] {
        let source = body.map_or_else(
            || "export default {};".to_owned(),
            |body| format!("export default {{ test: {{{body}}} }};"),
        );
        write(root, "base.ts", &source);
        let empty = merged_scope(root, "", "").unwrap();
        assert_eq!(empty.is_some(), body.is_some(), "{source}");
        if let Some(body) = body {
            assert!(empty.as_ref().unwrap().contains(body), "{empty:?}");
            scopes.push(empty.clone().unwrap());
        }
        for value in ["null", "undefined", "void 0"] {
            let actual = merged_scope(root, &format!("test: {value}"), "").unwrap();
            assert_eq!(actual, empty, "{source}, {value}");
        }
    }
    assert_eq!(scopes.len(), 2);
    assert_ne!(scopes[0], scopes[1]);
}

/// Concrete override text remains distinct from an absent override and from its opposite.
#[test]
fn concrete_overrides_participate_in_the_comparison_scope() {
    let directory = review_fixture("base.ts", "export default { test: { globals: true } };");
    let root = directory.path();
    let inherited = merged_scope(root, "", "").unwrap().unwrap();
    let mut scopes = Vec::new();
    for body in [" globals: true ", " globals: false "] {
        let scope = merged_scope(root, &format!("test: {{{body}}}"), "")
            .unwrap()
            .unwrap();
        assert!(scope.contains(body), "{scope}");
        assert_ne!(scope, inherited);
        scopes.push(scope);
    }
    assert_eq!(scopes.len(), 2);
    assert_ne!(scopes[0], scopes[1]);
}

/// Unsupported values and trailing expressions are errors, never successful empty scopes.
#[test]
fn unreadable_overrides_do_not_become_absent_scopes() {
    let directory = review_fixture("base.ts", "export default { test: { globals: true } };");
    for value in [
        "false",
        "getOptions()",
        "({ globals: true })",
        "{ globals: true } || {}",
    ] {
        let error = merged_scope(directory.path(), &format!("test: {value}"), "").expect_err(value);
        assert!(
            error.contains("`test` value cannot be read"),
            "{value}: {error}"
        );
    }
    assert!(merged_scope(directory.path(), "test: {}", "")
        .unwrap()
        .is_some());
}

/// A side-effect import prevents proving undefined is unchanged, while literal null is known.
#[test]
fn side_effect_imports_keep_undefined_scope_uncertain() {
    let directory = review_fixture("base.ts", "export default { test: { globals: true } };");
    let header = "import './effects';";
    write(directory.path(), "effects.ts", "export {};\n");
    let error = merged_scope(directory.path(), "test: undefined", header).unwrap_err();
    assert!(error.contains("`test` value cannot be read"), "{error}");
    assert_eq!(
        merged_scope(directory.path(), "test: null", header).unwrap(),
        merged_scope(directory.path(), "", "").unwrap()
    );
}

/// Missing files fail; a readable config at the same path returns its actual test body.
#[test]
fn missing_config_scope_is_an_error_instead_of_absent() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("missing.ts");
    let error = resolved_config_test_scope_within(directory.path(), &path).unwrap_err();
    assert!(error.contains("cannot resolve"), "{error}");
    assert!(error.contains("missing.ts"), "{error}");
    write(
        directory.path(),
        "missing.ts",
        "export default { test: { globals: true } };",
    );
    assert_eq!(
        resolved_config_test_scope_within(directory.path(), &path).unwrap(),
        Some("{ globals: true }".to_owned())
    );
}

/// An empty root override inherits exactly one project with both base scalars intact.
#[test]
fn empty_root_merge_retains_the_inherited_project() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write(root, "vitest.config.ts", "import { mergeConfig } from 'vitest/config'; import base from './base'; export default mergeConfig(base, {});");
    for enabled in [true, false] {
        write(
            root,
            "base.ts",
            &format!("export default {{ test: {{ name: 'inherited', globals: {enabled} }} }};"),
        );
        let set = resolve_projects(root);
        let project = single_project(&set);
        assert!(
            set.config_found && !set.truncated && !set.has_unresolved_entries,
            "{set:?}"
        );
        assert_eq!(project.name.as_deref(), Some("inherited"));
        let actual = match project.globals {
            GlobalsDetection::Enabled { .. } => Some(true),
            GlobalsDetection::Disabled { .. } => Some(false),
            GlobalsDetection::Unknown { .. } => None,
        };
        assert_eq!(actual, Some(enabled), "{set:?}");
        assert!(set.diagnostics.is_empty(), "{set:?}");
    }
}
