use super::*;

/// A complete export summary serves each lookup from the retained name table.
#[test]
fn complete_export_lookups_share_retained_names() {
    use crate::memory::HeapBytes;

    let dir = tempfile::tempdir().unwrap();
    let helper = dir.path().join("helper.ts");
    let names = (0..128)
        .map(|index| format!("test as register_{index}"))
        .collect::<Vec<_>>()
        .join(", ");
    fs::write(&helper, format!("export {{ {names} }} from 'vitest'")).unwrap();
    let setting = Setting {
        dialect: &DIALECT,
        globals: false,
        root: dir.path(),
        major: crate::framework::Formatting::Vitest5,
    };
    let mut modules = Modules::default();
    let cold = modules.exports(&helper, setting, 1).unwrap();
    let bytes = modules.cache.heap_bytes();
    let warm = modules.exports(&helper, setting, 1).unwrap();
    let retained = modules.cache.get(&setting.key(&helper)).unwrap();
    assert_eq!(modules.work.analyses, 1);
    assert_eq!(modules.cache.heap_bytes(), bytes);

    let selected = "register_127";
    let (retained_key, retained_export) = retained.names.get_key_value(selected).unwrap();
    assert!(matches!(
        retained_export,
        super::super::Export::Api {
            registers: Registers::Test,
            ..
        }
    ));
    for proof in [cold, warm] {
        let (key, export) = proof.names.get_key_value(selected).unwrap();
        assert_eq!(export, retained_export);
        assert_eq!(key.as_ptr(), retained_key.as_ptr(), "lookup copied a name");
    }
}

#[test]
fn a_module_outside_the_root_is_not_followed() {
    let dir = tempfile::tempdir().unwrap();
    let inner = dir.path().join("inner");
    fs::create_dir_all(&inner).unwrap();
    fs::write(
        dir.path().join("helper.ts"),
        "import { it } from 'vitest'\nexport function shared() { it('a', () => {}) }",
    )
    .unwrap();
    let main = "import { shared } from '../helper'\nshared()";
    let path = inner.join("a.test.ts");
    fs::write(&path, main).unwrap();
    let parsed = parse(&path, main).unwrap();
    fn setting(root: &Path) -> Setting<'_> {
        Setting {
            dialect: &DIALECT,
            globals: false,
            root,
            major: crate::framework::Formatting::Unknown,
        }
    }
    let mut modules = Modules::default();
    let outside = inventory(
        Input::new(&path, main, &parsed, setting(&inner)),
        &mut modules,
    );
    assert!(outside.sites.is_empty());
    let inside = inventory(
        Input::new(&path, main, &parsed, setting(dir.path())),
        &mut Modules::default(),
    );
    assert_eq!(inside.sites.len(), 1);
}

/// One run's module cache serves projects with and without globals, each reading its own way.
#[test]
fn a_shared_helper_is_read_under_each_projects_globals() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("helper.ts"),
        "export function register() { test('a', () => {}) }",
    )
    .unwrap();
    let main = "import { register } from './helper'\nregister()";
    let path = dir.path().join("a.test.ts");
    fs::write(&path, main).unwrap();
    let parsed = parse(&path, main).unwrap();
    let setting = |globals| Setting {
        dialect: &DIALECT,
        globals,
        root: dir.path(),
        major: crate::framework::Formatting::Unknown,
    };
    let mut modules = Modules::default();
    let without = inventory(
        Input::new(&path, main, &parsed, setting(false)),
        &mut modules,
    );
    assert!(without.sites.is_empty());
    let with = inventory(
        Input::new(&path, main, &parsed, setting(true)),
        &mut modules,
    );
    assert_eq!(with.sites.len(), 1, "the helper registers under globals");
}

/// A module the depth limit cut short is read again from nearer the test file.
#[test]
fn a_lookup_cut_by_the_depth_limit_is_not_cached() {
    let dir = tempfile::tempdir().unwrap();
    let links = crate::inventory::MAX_DEPTH + 2;
    for link in 0..links {
        fs::write(
            dir.path().join(format!("c{link}.ts")),
            format!("export {{ register }} from './c{}'", link + 1),
        )
        .unwrap();
    }
    fs::write(
        dir.path().join(format!("c{links}.ts")),
        "import { test } from 'vitest'\nexport function register() { test('a', () => {}) }",
    )
    .unwrap();
    let setting = Setting {
        dialect: &DIALECT,
        globals: false,
        root: dir.path(),
        major: crate::framework::Formatting::Unknown,
    };
    let mut modules = Modules::default();
    let mut read = |name: &str, main: &str| {
        let path = dir.path().join(name);
        fs::write(&path, main).unwrap();
        let parsed = parse(&path, main).unwrap();
        inventory(Input::new(&path, main, &parsed, setting), &mut modules)
            .sites
            .len()
    };
    assert_eq!(
        read("far.test.ts", "import { register } from './c0'\nregister()"),
        0
    );
    assert_eq!(
        read(
            "near.test.ts",
            "import { register } from './c3'\nregister()"
        ),
        1
    );
}

#[test]
fn every_export_form_carries_a_wrapper() {
    let (found, _) = inventory_of(
        "import { renamed, fromBarrel } from './barrel'\n\
         import byDefault from './default'\n\
         import anonymous from './anonymous'\n\
         renamed()\nfromBarrel()\nbyDefault()\nanonymous()",
        &[
            (
                "helpers.ts",
                "import { it } from 'vitest'\n\
                 function shared() { it('a', () => {}) }\n\
                 const arrow = () => it('b', () => {})\n\
                 export { shared as renamed }\n\
                 export { arrow as fromBarrel }",
            ),
            ("barrel.ts", "export * from './helpers'"),
            (
                "default.ts",
                "import { it } from 'vitest'\nfunction named() { it('c', () => {}) }\nexport default named",
            ),
            (
                "anonymous.ts",
                "import { it } from 'vitest'\nexport default function () { it('d', () => {}) }",
            ),
        ],
        false,
    );
    assert_eq!(found.sites.len(), 4, "{:?}", found.sites);
    assert!(found
        .sites
        .iter()
        .all(|site| site.kind == SiteKind::Wrapper(Reach::Tasks)));
}
