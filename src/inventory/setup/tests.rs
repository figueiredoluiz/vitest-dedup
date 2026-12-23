//! Capability admission uses resolved bindings rather than identifier spelling.

use super::*;
use std::path::Path;

/// Measure a source's capability refusal through the shared owned scope model.
fn capability(source: &str) -> bool {
    let parsed = crate::lang::parse(Path::new("case.ts"), source).unwrap();
    assert_eq!(parsed.parse_errors, 0, "{source}");
    setup_access(
        &parsed,
        Setting {
            dialect: &crate::framework::vitest::DIALECT,
            globals: false,
            root: Path::new("."),
            major: crate::framework::Formatting::Vitest5,
        },
    )
}

/// Moving the import name or adding erased references does not create a runtime capability.
#[test]
fn unused_mocking_bindings_are_not_setup_capabilities() {
    for import in ["vi", "vitest", "vi as tools", "vitest as tools"] {
        let local = import.split_whitespace().last().unwrap();
        for use_site in [
            String::new(),
            format!("type Tools = typeof {local};"),
            format!("export type {{ {local} }};"),
            format!("function shadow({local}: number) {{ return {local}; }}"),
        ] {
            let source = format!("import {{ {import} }} from 'vitest'; {use_site}");
            assert!(!capability(&source), "{source}");
        }
    }
}

/// Runtime uses, aliases and exports keep their capability, including deferred callback reads.
#[test]
fn read_mocking_bindings_keep_their_setup_capability() {
    for import in ["vi", "vitest", "vi as tools", "vitest as tools"] {
        let local = import.split_whitespace().last().unwrap();
        for use_site in [
            format!("{local}.fn();"),
            format!("const alias = {local};"),
            format!("{local} = {{}};"),
            format!("export {{ {local} }};"),
            format!("typeof {local};"),
            format!("function deferred() {{ {local}.mock('./runner'); }}"),
            format!("eval('{local}.fn()');"),
            format!("function opaque() {{ eval('{local}.fn()'); }}"),
        ] {
            let source = format!("import {{ {import} }} from 'vitest'; {use_site}");
            assert!(capability(&source), "{source}");
        }
    }
    assert!(capability("import * as api from 'vitest'"));
    assert!(capability("export {vi} from 'vitest'"));
    assert!(capability("import {unknownUtility} from 'vitest'"));
    assert!(!capability("import type {vi} from 'vitest'"));
    assert!(!capability("import {type vi} from 'vitest'"));
}

/// Recovered syntax cannot establish that the recorded import references are complete.
#[test]
fn recovered_modules_keep_setup_capability() {
    for source in [
        "import {vi} from 'vitest'; let duplicate; let duplicate;",
        "import {vi} from 'vitest'; x = a ?? b || c;",
    ] {
        let parsed = crate::lang::parse(Path::new("case.ts"), source).unwrap();
        assert!(parsed.parse_errors != 0 || !parsed.module_syntax_proved);
        assert!(setup_access(
            &parsed,
            Setting {
                dialect: &crate::framework::vitest::DIALECT,
                globals: false,
                root: Path::new("."),
                major: crate::framework::Formatting::Vitest5,
            },
        ));
    }
}

/// Emitted JSX and decorated metadata can read imports without ordinary runtime references.
#[test]
fn implicit_emission_keeps_setup_capability() {
    for (path, source) in [
        ("case.tsx", "/** @jsx tools.resetModules */ import {vi as tools} from 'vitest'; const view = <span />;"),
        ("case.jsx", "/** @jsx tools.resetModules */ import {vi as tools} from 'vitest'; const view = <span />;"),
        ("case.tsx", "/** @jsx other @jsxFrag tools */ import {vi as tools} from 'vitest'; const view = <></>;"),
    ] {
        let parsed = crate::lang::parse(Path::new(path), source).unwrap();
        assert_eq!(parsed.parse_errors, 0, "{source}");
        assert!(parsed.module_syntax_proved, "{source}");
        let symbol = parsed
            .scopes
            .symbols()
            .find(|&symbol| parsed.scopes.symbol(symbol).name == "tools")
            .unwrap();
        assert!(
            !parsed.scopes.symbol(symbol).references.iter()
                .any(|reference| reference.value || reference.write),
            "{source}"
        );
        assert!(
            setup_access(
                &parsed,
                Setting {
                    dialect: &crate::framework::vitest::DIALECT,
                    globals: false,
                    root: Path::new("."),
                    major: crate::framework::Formatting::Vitest5,
                }
            ),
            "{source}"
        );
    }
    assert!(!capability(
        "/** @jsx tools.resetModules */ import {vi as tools} from 'vitest'; const view = null;"
    ));
    assert!(capability(
        "import {vi as tools} from 'vitest'; const decorate = () => {}; class Box { @decorate field!: tools }"
    ));
}
