//! Identities shared by the normalization of multiple files.

use super::exports::exported;
use crate::normal::Setting;
use std::fs;

/// Refused export queries must not retain an incomplete identity in the shared cache.
#[test]
fn config_traversal_does_not_cache_unproved_export_identities() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let config = root.join("tsconfig.json");
    let helper = root.join("helper.ts");
    let bases: Vec<_> = (0..32)
        .map(|index| {
            let name = format!("./base-{index}.json");
            fs::write(root.join(&name), "{}").unwrap();
            name
        })
        .collect();
    fs::write(&config, serde_json::json!({ "extends": bases }).to_string()).unwrap();
    fs::write(root.join("values.ts"), "export const value = 42;").unwrap();
    fs::write(
        &helper,
        "import { value } from './values'; export const computed = [value];
         export { value as direct } from './values';",
    )
    .unwrap();
    let exports = crate::normal::Exports::default();
    let setting = Setting {
        dialect: &crate::framework::vitest::DIALECT,
        root,
        exports: &exports,
        formatting: crate::framework::Formatting::Unknown,
    };
    let names = ["computed", "direct"];
    let refused = names.map(|name| exported(&helper, name, setting));
    // The expression gets a provisional identity. The direct re-export needs a resolved file.
    assert!(refused[0].is_some());
    assert!(refused[1].is_none());
    assert!(exports.known.borrow().is_empty());

    fs::write(config, "{}").unwrap();
    for (name, previous) in names.into_iter().zip(refused) {
        let resolved = exported(&helper, name, setting).expect(name);
        assert_ne!(Some(&resolved), previous.as_ref());
        let key = (helper.clone(), name.to_owned());
        assert_eq!(exports.known.borrow().get(&key), Some(&Some(resolved)));
    }
}
