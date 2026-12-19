//! Working resolver traversal budget and refusal transport contracts.

use super::*;

/// Ownership is decided for each importer, even when both files have the same parent.
#[test]
fn config_discovery_preserves_each_importers_owner() {
    use std::fs;

    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let tests = root.join("tests");
    fs::create_dir(&tests).unwrap();
    let outer = root.join("outer.ts");
    let inner = tests.join("inner.ts");
    for file in [&outer, &inner] {
        fs::write(file, "export const value = 1;").unwrap();
    }
    fs::write(
        root.join("tsconfig.json"),
        r#"{"compilerOptions":{"paths":{"~binding":["./outer.ts"]},"verbatimModuleSyntax":true}}"#,
    )
    .unwrap();
    fs::write(
        tests.join("tsconfig.json"),
        r#"{"files":["inner.test.ts"],"compilerOptions":{"paths":{"~binding":["./inner.ts"]}}}"#,
    )
    .unwrap();
    let outer_importer = tests.join("outer.test.ts");
    let inner_importer = tests.join("inner.test.ts");
    for file in [&outer_importer, &inner_importer] {
        fs::write(file, "import '~binding';").unwrap();
    }
    let cases = [
        (&outer_importer, &outer, true),
        (&inner_importer, &inner, false),
    ];
    for order in [cases, [cases[1], cases[0]]] {
        let mut resolver = ManifestResolver::new(super::super::resolve::options(), |_| {});
        for (from, expected, verbatim) in order {
            let result = resolver.resolve_file(from, "~binding", root).unwrap();
            assert_eq!(
                result.path().canonicalize().unwrap(),
                expected.canonicalize().unwrap()
            );
            assert_eq!(
                resolver.emit_options(from, root).unwrap().verbatim,
                verbatim
            );
        }
    }
}

/// The same config graph has one admission result, irrespective of prior cache contents.
#[test]
fn config_traversal_admission_is_stable_with_a_warm_cache() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let bases: Vec<_> = (0..32)
        .map(|index| {
            let name = format!("base-{index}.json");
            std::fs::write(root.join(&name), "{}").unwrap();
            format!("./{name}")
        })
        .collect();
    let at_limit = root.join("at-limit.json");
    let past_limit = root.join("past-limit.json");
    for (owner, bases) in [(&at_limit, &bases[..31]), (&past_limit, bases.as_slice())] {
        std::fs::write(owner, serde_json::json!({ "extends": bases }).to_string()).unwrap();
    }

    let outcomes = [false, true].map(|warm| {
        let mut resolver = ManifestResolver::new(ResolveOptions::default(), |_| {});
        if warm {
            resolver
                .validate_tsconfig(&root.join("base-0.json"))
                .unwrap();
        }
        let oversized = resolver.validate_tsconfig(&past_limit).is_ok();
        let repeated = resolver.validate_tsconfig(&past_limit).is_ok();
        let fits = resolver.validate_tsconfig(&at_limit).is_ok();
        [oversized, repeated, fits]
    });
    assert_eq!(
        outcomes,
        [[false, false, true]; 2],
        "cold and warm admission"
    );

    let mut resolver = ManifestResolver::new(ResolveOptions::default(), |_| {});
    assert!(matches!(
        resolver.validate_tsconfig(&past_limit),
        Err(LookupError::ConfigLimit(_))
    ));
    std::fs::copy(at_limit, &past_limit).unwrap();
    resolver
        .validate_tsconfig(&past_limit)
        .expect("repaired graph");
}

/// Validation and discovery charge one generated graph for every spelling of its project path.
#[test]
fn config_traversal_charges_generated_graph_once_per_lookup() {
    let directory = tempfile::tempdir().unwrap();
    let project = directory.path().join("project");
    std::fs::create_dir(&project).unwrap();
    let canonical = project.canonicalize().unwrap();
    #[cfg(unix)]
    let alternate = {
        let link = directory.path().join("linked");
        assert!(crate::confine::try_symlink(&project, &link));
        link
    };
    #[cfg(windows)]
    let alternate = crate::confine::ordinary_path(&canonical).into_owned();
    assert_generated_graph_limit(&project, &[&canonical, &alternate]);
}

/// A clean symlink spelling still selects the generated config when the target contains a fragment.
#[cfg(unix)]
#[test]
fn config_traversal_preserves_generated_lookup_through_a_symlink() {
    let directory = tempfile::tempdir().unwrap();
    let project = directory.path().join("project#real");
    let link = directory.path().join("linked");
    std::fs::create_dir(&project).unwrap();
    assert!(crate::confine::try_symlink(&project, &link));
    assert_generated_graph_limit(&project, &[&link]);
}

/// Check generated alias resolution and emission on both sides of the config read limit.
fn assert_generated_graph_limit(project: &Path, lookup_roots: &[&Path]) {
    use std::fs;
    let generated = project.join(".nuxt");
    fs::create_dir_all(&generated).unwrap();
    fs::write(project.join("nuxt.config.ts"), "export default {}").unwrap();
    fs::write(project.join("view.test.tsx"), "").unwrap();
    let helper = project.join("helper.ts");
    fs::write(&helper, "export const value = 1;").unwrap();
    let expected = helper.canonicalize().unwrap();
    let cap = MetadataReads::default().config_reads_left;
    let bases: Vec<_> = (0..cap)
        .map(|index| {
            let name = format!("./base-{index}.json");
            fs::write(generated.join(&name), "{}").unwrap();
            name
        })
        .collect();
    for (count, fits) in [(cap - 1, true), (cap, false)] {
        let config = serde_json::json!({
            "extends": &bases[..count],
            "compilerOptions": { "paths": { "~/*": ["../*"] }, "verbatimModuleSyntax": true }
        });
        fs::write(generated.join("tsconfig.json"), config.to_string()).unwrap();
        for root in lookup_roots {
            let mut resolver = ManifestResolver::new(super::super::resolve::options(), |_| {});
            let importer = root.join("view.test.tsx");
            let resolved = resolver.resolve_file(&importer, "~/helper", root);
            let emit = resolver.emit_options(&importer, root);
            assert_eq!(resolved.is_ok(), fits, "{root:?}: {resolved:?}");
            assert_eq!(emit.as_ref().is_ok_and(|options| options.verbatim), fits);
            if fits {
                assert_eq!(resolved.unwrap().path().canonicalize().unwrap(), expected);
            } else {
                assert!(matches!(resolved, Err(LookupError::ConfigLimit(_))));
                assert!(matches!(emit, Err(LookupError::ConfigLimit(_))));
            }
        }
    }
}

/// Small configs fit exactly until their combined text exceeds the byte allowance.
#[test]
fn config_traversal_byte_budget_is_aggregate() {
    let directory = tempfile::tempdir().unwrap();
    let mut reads = MetadataReads {
        config_bytes_left: 4,
        ..MetadataReads::default()
    };
    for name in ["a.json", "b.json"] {
        let path = directory.path().join(name);
        std::fs::write(&path, "{}").unwrap();
        assert_eq!(reads.read_config(&path).unwrap(), "{}");
    }
    let next = directory.path().join("a.json");
    assert_eq!(
        reads.read_config(&next).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
    assert_eq!(reads.config_refusal, Some(next));
}

/// A refused manifest read reports the ceiling it exceeded, including an equal pair.
#[test]
fn config_traversal_byte_ceilings_report_independent_refusals() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("package.json");
    let maximum = crate::package_json::MAX_BYTES;
    std::fs::write(&path, " ".repeat(maximum as usize + 1)).unwrap();
    for (remaining, manifest, traversal) in [
        (maximum - 1, false, true),
        (maximum, true, true),
        (maximum + 1, true, false),
    ] {
        let mut reads = MetadataReads {
            config_bytes_left: remaining,
            ..MetadataReads::default()
        };
        assert!(reads.read_config(&path).is_err(), "{remaining}");
        assert_eq!(reads.manifest_refusal.as_ref(), manifest.then_some(&path));
        assert_eq!(reads.config_refusal.as_ref(), traversal.then_some(&path));
    }
    std::fs::write(&path, " ".repeat(maximum as usize)).unwrap();
    let mut reads = MetadataReads {
        config_bytes_left: maximum,
        ..MetadataReads::default()
    };
    assert_eq!(reads.read_config(&path).unwrap().len() as u64, maximum);
    assert_eq!(reads.manifest_refusal, None);
    assert_eq!(reads.config_refusal, None);
}

/// A size-only refusal carries the file repair, and a proven graph refusal keeps priority.
#[test]
fn config_file_size_preserves_the_graph_budget() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("settings.json");
    let cap = crate::config::MAX_CONFIG_FILE_BYTES;
    let mut text = b"{}".to_vec();
    text.resize(cap as usize + 1, b' ');
    std::fs::write(&path, text).unwrap();
    for (remaining, file_limited) in [(cap - 1, false), (cap, false), (cap + 1, true)] {
        let mut reads = MetadataReads {
            config_bytes_left: remaining,
            ..MetadataReads::default()
        };
        assert_eq!(
            reads.read_config(&path).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        assert_eq!(reads.config_refusal.as_ref(), Some(&path));
        assert_eq!(reads.config_file_limited, file_limited);
        assert_eq!(reads.manifest_refusal, None);
    }
    let mut resolver = ManifestResolver::new(ResolveOptions::default(), |_| {});
    assert!(matches!(
        resolver.validate_tsconfig(&path),
        Err(LookupError::ConfigLimit(refused)) if refused == path
    ));
    std::fs::write(&path, "{}").unwrap();
    resolver.validate_tsconfig(&path).unwrap();
}

/// A refused lookup preserves the spelling of an importer that cannot be canonicalized.
#[test]
fn config_traversal_preserves_uncanonicalized_importer_identity() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let importer = root.join("unsaved.test.ts");
    let config = root.join("tsconfig.json");
    let specifier = "./shared";
    std::fs::File::create(&config)
        .unwrap()
        .set_len(MetadataReads::default().config_bytes_left + 1)
        .unwrap();
    let sources = crate::lang::Sources::default();
    assert_eq!(
        sources.module_key(&importer, specifier, root),
        format!("unverified-import:{importer:?}:{specifier:?}")
    );

    std::fs::write(config, "{}").unwrap();
    std::fs::write(&importer, "").unwrap();
    std::fs::write(root.join("shared.ts"), "export const shared = 1;").unwrap();
    assert_eq!(
        sources.module_key(&importer, specifier, root),
        "file:shared.ts"
    );
}

/// Both refusals are observed and the selected error retains a traversal import's path.
#[test]
fn config_traversal_reports_both_metadata_refusals() {
    use std::cell::Cell;
    thread_local! {
        static OBSERVED: Cell<[bool; 2]> = const { Cell::new([false; 2]) };
    }
    for (manifest, traversal) in [(false, false), (true, false), (false, true), (true, true)] {
        OBSERVED.set([false; 2]);
        let mut resolver = ManifestResolver::new(ResolveOptions::default(), |refusal| {
            let index = match refusal {
                ReadRefusal::Manifest => 0,
                ReadRefusal::Config { path, file_limited } => {
                    assert_eq!(path, Path::new("reached.json"));
                    assert!(!file_limited);
                    1
                }
            };
            let mut observed = OBSERVED.get();
            observed[index] = true;
            OBSERVED.set(observed);
        });
        let result = resolver.lookup((Path::new("test.ts"), None), |resolver| {
            let mut reads = resolver.fs.reads.lock().unwrap();
            reads.manifest_refusal = manifest.then(|| "package.json".into());
            reads.config_refusal = traversal.then(|| "reached.json".into());
            Ok(())
        });
        assert_eq!(OBSERVED.get(), [manifest, traversal]);
        assert_eq!(
            matches!(
                &result,
                Err(LookupError::Resolver(ResolveError::InvalidPackageConfig(path)))
                    if path == Path::new("package.json")
            ),
            manifest && !traversal
        );
        assert_eq!(
            matches!(
                &result,
                Err(LookupError::ConfigLimit(path)) if path == Path::new("reached.json")
            ),
            traversal
        );
        assert_eq!(result.is_ok(), !manifest && !traversal);
    }
}
