//! Tracked mocking capability does not replace the eager module-effects proof.

use vitest_dedup::framework::{vitest::DIALECT, Formatting};
use vitest_dedup::inventory::{runners, Setting};
use vitest_dedup::lang::Sources;

/// Resolve one owned module through the public template API.
fn read(source: &str) -> Result<runners::Template, runners::Refusal> {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("runner.ts");
    std::fs::write(&path, source).unwrap();
    runners::template(
        &Sources::default(),
        &path,
        "run",
        Setting {
            dialect: &DIALECT,
            globals: false,
            root: root.path(),
            major: Formatting::Vitest5,
        },
    )
}

/// Deferred mock uses cannot discharge eager module effects or receiver escapes.
#[test]
fn tracked_helper_mocks_keep_module_effect_refusals() {
    let callback = "export function run(){test('a',()=>{vi.fn()})}";
    for extra in [
        "",
        "type Mock = typeof vi;",
        "function shadow(vi){vi.unknown()}",
    ] {
        let source = format!("import {{test,vi}} from 'vitest'; {extra} {callback}");
        let template = read(&source).unwrap();
        assert_eq!(template.steps.len(), 1);
        assert_eq!(template.dependencies.len(), 1);
    }
    for extra in [
        "export {vi};",
        "const mock = vi.fn();",
        "function hidden(){vi.hoisted(()=>1)}",
        "function hidden(){consume(vi)}",
        "function hidden(){vi.doMock('./dependency')}",
        "function hidden(){require('./dependency')}",
    ] {
        let source = format!("import {{test,vi}} from 'vitest'; {extra} {callback}");
        assert!(
            matches!(read(&source), Err(runners::Refusal::ModuleEffects)),
            "{source}"
        );
    }
}
