//! Corpus regression controls.
use super::*;

/// Use an eligible configured parent even when the fallback is unavailable.
#[test]
fn config_scope_fixture_prefers_clean_configured_tempdir() {
    let scratch = config_scope_fixture();
    let root = scratch.path().canonicalize().unwrap();
    let preferred = root.join("preferred");
    let fallback = root.join("fallback");
    fs::create_dir(&preferred).unwrap();
    let select = |preferred: &Path, fallback: Option<&Path>| {
        config_scope_fixture_under(preferred, fallback, |_| Ok(()))
    };

    let directory = select(&preferred, None).unwrap();
    assert_eq!(directory.path().parent(), Some(preferred.as_path()));

    fs::write(
        preferred.join("tsconfig.json"),
        r#"{"compilerOptions":{"verbatimModuleSyntax":true}}"#,
    )
    .unwrap();
    let directory = select(&preferred, Some(&preferred)).unwrap();
    assert_eq!(directory.path().parent(), Some(preferred.as_path()));
    assert_eq!(
        fs::read_to_string(directory.path().join("tsconfig.json")).unwrap(),
        "{}"
    );

    fs::create_dir(&fallback).unwrap();
    let directory = select(&root.join("missing"), Some(&fallback)).unwrap();
    assert_eq!(directory.path().parent(), Some(fallback.as_path()));

    let directory = config_scope_fixture_under(&preferred, Some(&fallback), |fixture| {
        if fixture.parent() == Some(preferred.as_path()) {
            return Err(std::io::ErrorKind::Unsupported.into());
        }
        fs::write(fixture.join("prepared"), "")
    })
    .unwrap();
    assert_eq!(directory.path().parent(), Some(fallback.as_path()));
    assert!(directory.path().join("prepared").is_file());

    assert_ambient_fixture_fallback(&root, &fallback);
}

/// Check the assert ambient fixture fallback regression control.
fn assert_ambient_fixture_fallback(root: &Path, fallback: &Path) {
    let select = |preferred: &Path, fallback: Option<&Path>| {
        config_scope_fixture_under(preferred, fallback, |_| Ok(()))
    };
    let package = root.join("package");
    let nested = package.join("scratch");
    fs::create_dir_all(&nested).unwrap();
    for (marker, source) in [
        ("package.json", "{}"),
        ("vite.config.ts", "{}"),
        ("vitest.workspace.json", "{}"),
        ("tsconfig.json", r#"{"extends":"./missing.json"}"#),
    ] {
        let marker = package.join(marker);
        fs::write(&marker, source).unwrap();
        let directory = select(&nested, Some(fallback)).unwrap();
        assert_eq!(directory.path().parent(), Some(fallback));
        assert!(select(&nested, None).is_err());
        fs::remove_file(marker).unwrap();
    }
}
