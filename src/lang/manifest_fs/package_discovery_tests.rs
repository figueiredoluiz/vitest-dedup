//! Package metadata charged during working TypeScript configuration discovery.

use super::*;
use std::fs;

const MIB: usize = 1024 * 1024;
const PACKAGE_BYTES: usize = 8 * MIB;

/// Keep each installed manifest valid and within the existing per-file limit.
fn manifest(path: &Path, size: usize) {
    let text = r#"{"exports":"./tsconfig.json"}"#;
    fs::write(path, [text, &" ".repeat(size - text.len())].concat()).unwrap();
}

/// Create an inherited alias and emission option through package exports.
fn package_graph(root: &Path, config: &Path) -> PathBuf {
    fs::write(root.join("package.json"), "{}").unwrap();
    fs::write(root.join("helper.ts"), "export const value = 1").unwrap();
    let mut extends = Vec::new();
    for index in 0..8 {
        let name = format!("config-{index}");
        let package = root.join("node_modules").join(&name);
        fs::create_dir_all(&package).unwrap();
        manifest(&package.join("package.json"), MIB);
        fs::write(package.join("tsconfig.json"), "{}").unwrap();
        extends.push(name);
    }
    fs::create_dir_all(config.parent().unwrap()).unwrap();
    let settings = serde_json::json!({
        "extends": extends,
        "compilerOptions": {
            "paths": { "~/*": [root.join("*")] },
            "verbatimModuleSyntax": true
        }
    });
    fs::write(config, settings.to_string()).unwrap();
    let last = root.join("node_modules/config-7/package.json");
    // Account for the root's two-byte manifest.
    manifest(&last, PACKAGE_BYTES - 7 * MIB - 2);
    last
}

/// At the byte limit both importer entry points use the inherited configuration.
fn assert_discovered(resolver: &mut ManifestResolver, root: &Path, importer: &Path) {
    let resolved = resolver.resolve_file(importer, "~/helper", root).unwrap();
    assert_eq!(
        resolved.path().canonicalize().unwrap(),
        root.join("helper.ts").canonicalize().unwrap()
    );
    assert!(resolver.emit_options(importer, root).unwrap().verbatim);
}

/// The same inherited graph accepts its byte limit and retries after a refusal at the same path.
#[test]
fn package_discovery_admits_manifest_bytes_at_the_limit_and_retries() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let config = root.join("tsconfig.json");
    let last = package_graph(root, &config);
    let importer = root.join("view.test.tsx");
    fs::write(&importer, "").unwrap();
    let fresh = || ManifestResolver::new(super::super::resolve::options(), |_| {});
    let mut resolver = fresh();
    assert_discovered(&mut resolver, root, &importer);
    assert_discovered(&mut resolver, root, &importer);

    manifest(&last, MIB - 1);
    assert!(matches!(
        resolver.validate_tsconfig(&config),
        Err(LookupError::ConfigLimit(path)) if path.ends_with("package.json")
    ));
    assert!(matches!(
        resolver.validate_tsconfig(&config),
        Err(LookupError::ConfigLimit(_))
    ));
    let mut cold = fresh();
    assert!(matches!(
        cold.emit_options(&importer, root),
        Err(LookupError::ConfigLimit(_))
    ));
    manifest(&last, MIB - 2);
    resolver.validate_tsconfig(&config).unwrap();
    assert_discovered(&mut cold, root, &importer);
}

/// Sharing preset packages with another importer cannot lower the discovery charge.
#[test]
fn package_discovery_charges_shared_presets_for_each_importer() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let config = root.join("tsconfig.json");
    package_graph(root, &config);
    let overflow = root.join("node_modules/overflow");
    fs::create_dir(&overflow).unwrap();
    let overflow_manifest = overflow.join("package.json");
    fs::write(&overflow_manifest, r#"{"exports":"./tsconfig.json"}"#).unwrap();
    fs::write(overflow.join("tsconfig.json"), "{}").unwrap();

    let nested = root.join("nested");
    fs::create_dir(&nested).unwrap();
    let mut settings: serde_json::Value =
        serde_json::from_slice(&fs::read(config).unwrap()).unwrap();
    settings["extends"]
        .as_array_mut()
        .unwrap()
        .push("overflow".into());
    fs::write(nested.join("tsconfig.json"), settings.to_string()).unwrap();

    let healthy = root.join("healthy.test.ts");
    let excessive = nested.join("excessive.test.ts");
    for from in [&healthy, &excessive] {
        fs::write(from, "import '~/helper';").unwrap();
    }
    for warm in [false, true] {
        let mut resolver = ManifestResolver::new(super::super::resolve::options(), |_| {});
        if warm {
            assert_discovered(&mut resolver, root, &healthy);
        }
        assert!(matches!(
            resolver.resolve_file(&excessive, "~/helper", root),
            Err(LookupError::ConfigLimit(path))
                if path.canonicalize().unwrap() == overflow_manifest.canonicalize().unwrap()
        ));
        assert_discovered(&mut resolver, root, &healthy);
    }
}

/// A failed config must not prepay the manifests for a repaired graph at the same path.
#[test]
fn package_discovery_retries_native_errors_with_the_full_manifest_charge() {
    for explicit in [true, false] {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let config = root.join("tsconfig.json");
        let last = package_graph(root, &config);
        let base = last.with_file_name("tsconfig.json");
        let importer = root.join("view.test.tsx");
        fs::write(&importer, "").unwrap();
        fs::write(&base, "{ broken").unwrap();
        let fresh = || ManifestResolver::new(super::super::resolve::options(), |_| {});
        let discover = |resolver: &mut ManifestResolver| {
            if explicit {
                resolver.validate_tsconfig(&config)
            } else {
                resolver.emit_options(&importer, root).map(|_| ())
            }
        };
        let mut reused = fresh();
        assert!(matches!(
            discover(&mut reused),
            Err(LookupError::Resolver(
                ResolveError::TsconfigLoadFailed { .. }
            ))
        ));
        fs::write(&base, "{}").unwrap();
        manifest(&last, MIB - 1);
        assert!(matches!(
            discover(&mut fresh()),
            Err(LookupError::ConfigLimit(_))
        ));
        let retried = discover(&mut reused);
        assert!(
            matches!(retried, Err(LookupError::ConfigLimit(_))),
            "{retried:?}"
        );
        manifest(&last, MIB - 2);
        discover(&mut reused).unwrap();
    }
}

/// After Tsconfig discovery spends its allowance, an ordinary package lookup still reads metadata.
#[test]
fn package_discovery_budget_does_not_charge_ordinary_imports() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    package_graph(root, &root.join("tsconfig.json"));
    let package = root.join("node_modules/ordinary");
    fs::create_dir_all(&package).unwrap();
    fs::write(
        package.join("package.json"),
        r#"{"exports":"./selected.js"}"#,
    )
    .unwrap();
    let selected = package.join("selected.js");
    fs::write(&selected, "export const value = 1").unwrap();
    let mut resolver = ManifestResolver::new(super::super::resolve::options(), |_| {});
    let actual = resolver
        .resolve_file(&root.join("view.test.tsx"), "ordinary", root)
        .unwrap();
    assert_eq!(
        actual.path().canonicalize().unwrap(),
        selected.canonicalize().unwrap()
    );
}

/// Every observed byte ceiling is reported, including simultaneous unequal ceilings.
#[test]
fn package_discovery_preserves_independent_byte_refusals() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("package.json");
    for remaining in [MIB - 1, MIB, MIB + 1] {
        for size in [MIB - 1, MIB, MIB + 1, MIB + 2] {
            manifest(&path, size);
            let mut reads = MetadataReads {
                config_packages: Some(ConfigPackageReads {
                    bytes_left: remaining as u64,
                    ..ConfigPackageReads::default()
                }),
                ..MetadataReads::default()
            };
            let result = reads.read_manifest(&path);
            assert_eq!(
                (result.is_ok(), reads.config_refusal, reads.manifest_refusal),
                (
                    size <= remaining.min(MIB),
                    (size > remaining).then(|| path.clone()),
                    (size > MIB).then(|| path.clone())
                ),
                "manifest size {size}, aggregate allowance {remaining}",
            );
        }
    }
}

/// Resolve a generated Nuxt config through a clean spelling of a symlink target.
#[cfg(unix)]
#[test]
fn package_discovery_charges_generated_config_lookups() {
    let directory = tempfile::tempdir().unwrap();
    let project = directory.path().join("project#real");
    let root = directory.path().join("linked");
    fs::create_dir(&project).unwrap();
    assert!(crate::confine::try_symlink(&project, &root));
    let last = package_graph(&project, &project.join(".nuxt/tsconfig.json"));
    let importer = root.join("view.test.tsx");
    fs::write(&importer, "").unwrap();
    fs::write(root.join("nuxt.config.ts"), "export default {}").unwrap();
    let mut resolver = ManifestResolver::new(super::super::resolve::options(), |_| {});
    assert_discovered(&mut resolver, &root, &importer);
    manifest(&last, MIB - 1);
    assert!(matches!(
        resolver.resolve_file(&importer, "~/helper", &root),
        Err(LookupError::ConfigLimit(_))
    ));
}

/// Count the native manifest attempts when the nearest project manifest is above a nested config.
#[test]
fn package_discovery_bounds_missing_manifest_probes() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    fs::write(
        root.join("package.json"),
        r##"{"imports":{"#preset":"./preset.json"}}"##,
    )
    .unwrap();
    fs::write(root.join("preset.json"), "{}").unwrap();
    let mut folder = root.to_path_buf();
    let mut resolver = ManifestResolver::new(super::super::resolve::options(), |_| {});
    for depth in 1..=64 {
        folder.push("d");
        if depth < 63 {
            continue;
        }
        fs::create_dir_all(&folder).unwrap();
        let config = folder.join("settings.json");
        fs::write(&config, r##"{"extends":"#preset"}"##).unwrap();
        let outcome = resolver.validate_tsconfig(&config);
        if depth == 63 {
            assert!(outcome.is_ok(), "{outcome:?}");
        } else {
            assert!(
                matches!(outcome, Err(LookupError::ConfigLimit(_))),
                "{outcome:?}"
            );
        }
    }
}
