//! Existing merge arrays contracts, sharing the original fixtures.
use super::*;

/// Verify merge arrays apply defaults only after explicit merging.
#[test]
fn review_merge_arrays_apply_defaults_only_after_explicit_merging() {
    let directory = tempfile::tempdir().unwrap();
    let all = merge_all_arrays("base/**");
    let empty = merge_all_arrays("empty").replace("['empty']", "[]");
    let null_base = merge_all_arrays("empty").replace("['empty']", "null");
    for (base, own, expected) in [
        ("{}", all.as_str(), "base/**"),
        (all.as_str(), empty.as_str(), "base/**"),
        (null_base.as_str(), all.as_str(), "base/**"),
    ] {
        let (_, fields) = merged_review_fields(directory.path(), base, own);
        for patterns in merge_array_channels(&fields) {
            assert_eq!(patterns, &GlobPatterns::Known(vec![expected.to_owned()]));
        }
    }
    write(directory.path(), "base.ts", "export default { test: {} };");
    write(directory.path(), "middle.ts", &format!("import {{ mergeConfig }} from 'vitest/config'; import base from './base'; export default mergeConfig(base, {{ test: {all} }});"));
    write(directory.path(), "merged.ts", &format!("import {{ mergeConfig }} from 'vitest/config'; import base from './middle'; export default mergeConfig(base, {{ test: {empty} }});"));
    let (_, fields) = resolve_standalone_config(&directory.path().join("merged.ts")).unwrap();
    for patterns in merge_array_channels(&fields) {
        assert_eq!(patterns, &GlobPatterns::Known(vec!["base/**".to_owned()]));
    }
}

/// Verify merge nullish overrides preserve arrays groups scalars and name.
#[test]
fn review_merge_nullish_overrides_preserve_arrays_groups_scalars_and_name() {
    let directory = tempfile::tempdir().unwrap();
    let all = merge_all_arrays("base/**").replacen("{", "{ name: 'base-name',", 1);
    for nullish in ["null", "undefined", "void 0"] {
        let own = merge_all_arrays("empty")
            .replace("['empty']", nullish)
            .replace("true", nullish)
            .replacen("{", &format!("{{ name: {nullish},"), 1);
        let (name, fields) = merged_review_fields(directory.path(), &all, &own);
        assert_eq!(name.as_deref(), Some("base-name"));
        assert!(matches!(fields.globals, GlobalsDetection::Enabled { .. }));
        assert!(matches!(
            fields.typecheck_enabled,
            TypecheckAdmission::Enabled
        ));
        for patterns in merge_array_channels(&fields) {
            assert_eq!(patterns, &GlobPatterns::Known(vec!["base/**".to_owned()]));
        }
        for own in [
            nullish.to_owned(),
            format!("{{ benchmark: {nullish}, typecheck: {nullish} }}"),
        ] {
            let (_, fields) = merged_review_fields(directory.path(), &all, &own);
            for patterns in merge_array_channels(&fields) {
                assert_eq!(patterns, &GlobPatterns::Known(vec!["base/**".to_owned()]));
            }
        }
    }
    assert_non_nullish_overrides(directory.path(), &all);
}

/// Verify merge unknown arrays cannot be replaced by known overrides.
#[test]
fn review_merge_unknown_arrays_cannot_be_replaced_by_known_overrides() {
    let directory = tempfile::tempdir().unwrap();
    for (base, own) in [
        ("{ include: makePatterns() }", "{ include: ['own/**'] }"),
        ("{ include: ['base/**'] }", "{ include: makePatterns() }"),
        ("{ include: makePatterns() }", "{}"),
        ("{}", "{ include: makePatterns() }"),
    ] {
        let (_, fields) = merged_review_fields(directory.path(), base, own);
        assert!(matches!(fields.include, GlobPatterns::Unknown { .. }));
    }
    write(directory.path(), "merged.ts", "import { mergeConfig } from 'vitest/config'; import base from './missing'; export default mergeConfig(base, { test: { globals: true, include: ['own/**'] } });");
    let (_, fields) = resolve_standalone_config(&directory.path().join("merged.ts")).unwrap();
    assert!(matches!(fields.globals, GlobalsDetection::Enabled { .. }));
    for patterns in merge_array_channels(&fields) {
        assert!(matches!(patterns, GlobPatterns::Unknown { .. }));
    }
}

/// Verify named import variants require the selected static export.
#[test]
fn review_named_import_variants_require_the_selected_static_export() {
    let directory = tempfile::tempdir().unwrap();
    for header in [
        "import { preset as base } from './base';",
        "import { preset } from './base';",
        "import unused, { preset as base } from './base';",
        "// 日本🙂\nimport { other, /* binding */ preset as base }\nfrom './base';",
    ] {
        let local = if header.contains("{ preset }") {
            "preset"
        } else {
            "base"
        };
        for literal in [
            "{ test: { name: 'selected', globals: true } }",
            "defineConfig({ test: { name: 'selected', globals: true } })",
            "defineProject({ test: { name: 'selected', globals: true } })",
        ] {
            write(directory.path(), "base.ts", &format!("import {{ defineConfig, defineProject }} from 'vitest/config'; export const other = {{}}; export const preset = {literal}; export default {{ test: {{ globals: false }} }};"));
            write(directory.path(), "merged.ts", &format!("import {{ mergeConfig }} from 'vitest/config'; {header} export default mergeConfig({local}, {{}});"));
            let (name, fields) =
                resolve_standalone_config(&directory.path().join("merged.ts")).unwrap();
            assert_eq!(name.as_deref(), Some("selected"));
            assert!(matches!(fields.globals, GlobalsDetection::Enabled { .. }));
        }
    }
    assert_named_import_refusals(directory.path());
}

/// Verify merge arrays preserve every explicit base channel.
#[test]
fn review_merge_arrays_preserve_every_explicit_base_channel() {
    let directory = review_fixture(
        "base.ts",
        &format!(
            "export default {{ test: {} }};",
            merge_all_arrays("base/**")
        ),
    );
    write(directory.path(), "merged.ts", &format!("import {{ mergeConfig }} from 'vitest/config'; import base from './base'; export default mergeConfig(base, {{ test: {} }});", merge_all_arrays("pkg/**")));
    let (_, fields) = resolve_standalone_config(&directory.path().join("merged.ts")).unwrap();
    for patterns in merge_array_channels(&fields) {
        assert_eq!(
            patterns,
            &GlobPatterns::Known(vec!["base/**".to_owned(), "pkg/**".to_owned()])
        );
    }
}

/// Verify named merge base selects named export over default.
#[test]
fn review_named_merge_base_selects_named_export_over_default() {
    let directory = review_fixture("base.ts", "export const preset = { test: { name: 'named', globals: true, include: ['named/**'] } }; export default { test: { name: 'default', globals: false, include: ['wrong/**'] } };");
    write(directory.path(), "merged.ts", "import { mergeConfig } from 'vitest/config'; import { preset as base } from './base'; export default mergeConfig(base, {});");
    let (name, fields) = resolve_standalone_config(&directory.path().join("merged.ts")).unwrap();
    assert_eq!(name.as_deref(), Some("named"));
    assert!(matches!(fields.globals, GlobalsDetection::Enabled { .. }));
    assert_eq!(
        fields.include,
        GlobPatterns::Known(vec!["named/**".to_owned()])
    );
}

/// Unknown operands and shadowed undefined remain distinct from nullish preservation.
fn assert_non_nullish_overrides(root: &Path, all: &str) {
    let (_, fields) = merged_review_fields(
        root,
        "{ typecheck: { enabled: true } && { enabled: false } }",
        "{}",
    );
    assert!(matches!(
        fields.typecheck_enabled,
        TypecheckAdmission::Unknown { .. }
    ));
    write(root, "merged.ts", "import { mergeConfig } from 'vitest/config'; import base from './base'; export default mergeConfig(base, { test: { globals: null } && { globals: false } });");
    assert!(resolve_standalone_config(&root.join("merged.ts")).is_none());
    for operator in ["&&", "||", "??"] {
        let own = format!("{{ benchmark: {{ include: null }} {operator} {{ include: ['own/**'] }}, typecheck: {{ enabled: null }} {operator} {{ enabled: false }} }}");
        let (_, fields) = merged_review_fields(root, all, &own);
        assert!(
            matches!(fields.benchmark_include, GlobPatterns::Unknown { .. }),
            "{own}"
        );
        assert!(
            matches!(fields.typecheck_enabled, TypecheckAdmission::Unknown { .. }),
            "{own}"
        );
    }
    write(root, "merged.ts", "import { mergeConfig } from 'vitest/config'; import base from './base'; const unrelated = 1; let other = 2; var third = 3; export default mergeConfig(base, { test: { include: undefined } });");
    let (_, fields) = resolve_standalone_config(&root.join("merged.ts")).unwrap();
    assert_eq!(
        fields.include,
        GlobPatterns::Known(vec!["base/**".to_owned()])
    );
    for declaration in [
        "const undefined = ['other/**'];",
        "let undefined = ['other/**'];",
        "var undefined = ['other/**'];",
        "import { other as undefined } from './other';",
        "function undefined() {}",
    ] {
        write(root, "merged.ts", &format!("import {{ mergeConfig }} from 'vitest/config'; import base from './base'; {declaration} export default mergeConfig(base, {{ test: {{ include: undefined }} }});"));
        let (_, fields) = resolve_standalone_config(&root.join("merged.ts")).unwrap();
        assert!(
            matches!(fields.include, GlobPatterns::Unknown { .. }),
            "{declaration}"
        );
    }
}

/// Default aliases resolve while unsupported named export declarations and clauses refuse.
fn assert_named_import_refusals(root: &Path) {
    write(
        root,
        "base.ts",
        "export default { test: { globals: true } };",
    );
    write(root, "merged.ts", "import { mergeConfig } from 'vitest/config'; import { default as base } from './base'; export default mergeConfig(base, {});");
    assert!(matches!(
        resolve_standalone_config(&root.join("merged.ts"))
            .unwrap()
            .1
            .globals,
        GlobalsDetection::Enabled { .. }
    ));
    for source in [
        "export default { test: { globals: true } };",
        "export const wrong = { test: { globals: true } };",
        "export let preset = { test: { globals: true } };",
        "const preset = { test: { globals: true } }; export { preset };",
        "export const preset = makeConfig();",
        "import { defineConfig } from 'vitest/config'; export const preset = defineConfig;",
        "import { defineConfig } from 'vitest/config'; export const preset = defineConfig(null);",
        "export const preset = { test: { globals: true } } || other;",
        "export const preset = unknown({ test: { globals: true } });",
        "// export const preset = { test: { globals: true } };",
        "function f() { const preset = { test: { globals: true } }; }",
        "export const preset = { test: { globals: true } }; preset.test.globals = false;",
        r"export const preset = { test: { globals: true } }; p\u0072eset.test.globals = false;",
    ] {
        write(root, "base.ts", source);
        write(root, "merged.ts", "import { mergeConfig } from 'vitest/config'; import { preset as base } from './base'; export default mergeConfig(base, {});");
        assert!(
            resolve_standalone_config(&root.join("merged.ts")).is_none(),
            "{source}"
        );
    }
    for clause in [
        "type { preset as base }",
        "{ type preset as base }",
        "{ preset as another }",
        "{ unused, wrong }",
        "* as base",
    ] {
        assert!(
            imported_config_binding(clause, "base").is_none(),
            "{clause}"
        );
    }
    assert!(imported_config_binding("} {base", "base").is_none());
}
