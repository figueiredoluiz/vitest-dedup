//! Architectural vocabulary boundary checks for framework-neutral source.

use super::COLLISIONS;
use crate::framework::{self, vitest::DIALECT};
use std::collections::HashSet;
use std::path::Path;

/// Framework-neutral source files and directories: no string literal in their production code
/// may be a name the dialect declares. Unit tests (`tests.rs`, `tests/`) are exempt: they spell the
/// API in the sources they analyze. New neutral modules join this list as they land.
const NEUTRAL: &[&str] = &[
    "src/behavior.rs",
    "src/behavior",
    "src/framework.rs",
    "src/lang.rs",
    "src/lang",
    "src/inventory.rs",
    "src/inventory",
    "src/normal.rs",
    "src/normal",
    "src/corpus.rs",
    "src/corpus",
];

/// The string literals in `source`, with `//` comments removed first so prose may name the API.
fn string_literals(source: &str) -> Vec<String> {
    let mut literals = Vec::new();
    for line in source.lines() {
        let mut chars = line.chars().peekable();
        let mut current: Option<String> = None;
        while let Some(c) = chars.next() {
            match (&mut current, c) {
                (None, '/') if chars.peek() == Some(&'/') => break,
                (None, '"') => current = Some(String::new()),
                (Some(text), '\\') => {
                    if let Some(escaped) = chars.next() {
                        text.push(escaped);
                    }
                }
                (Some(_), '"') => literals.extend(current.take()),
                (Some(text), c) => text.push(c),
                (None, _) => {}
            }
        }
    }
    literals
}

/// Every `.rs` file a `NEUTRAL` entry names, recursively for directories.
fn neutral_files(root: &Path) -> Vec<std::path::PathBuf> {
    let mut files = Vec::new();
    let mut pending: Vec<_> = NEUTRAL.iter().map(|entry| root.join(entry)).collect();
    while let Some(path) = pending.pop() {
        assert!(
            path.exists(),
            "neutral entry {} does not exist",
            path.display()
        );
        if path.is_dir() {
            for entry in std::fs::read_dir(&path).unwrap() {
                pending.push(entry.unwrap().path());
            }
        } else if path.extension().is_some_and(|extension| extension == "rs")
            && !is_unit_test(path.strip_prefix(root).unwrap_or(&path))
        {
            files.push(path);
        }
    }
    files
}

/// Whether `path`, relative to the repository, holds unit tests rather than production code.
fn is_unit_test(path: &Path) -> bool {
    path.file_name().is_some_and(|name| name == "tests.rs")
        || path
            .components()
            .any(|component| component.as_os_str() == "tests")
}

/// The names in `literals` that `names` declares.
fn violations<'a>(literals: &'a [String], names: &HashSet<&str>) -> Vec<&'a str> {
    literals
        .iter()
        .map(String::as_str)
        .filter(|literal| names.contains(literal))
        .collect()
}

#[test]
fn neutral_modules_spell_no_api_name() {
    let names: HashSet<&str> = DIALECT.names().collect();
    assert!(
        names.len() >= 30,
        "the dialect declares only {} names",
        names.len()
    );
    let files = neutral_files(Path::new(env!("CARGO_MANIFEST_DIR")));
    for (file, literal) in COLLISIONS {
        assert!(
            names.contains(literal),
            "{literal} is no longer an API name; drop its exemption"
        );
        let source =
            std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(file)).unwrap();
        assert!(
            string_literals(&source)
                .iter()
                .any(|found| found == literal),
            "{file} no longer spells {literal}; drop its exemption"
        );
    }
    assert!(
        files.len() >= NEUTRAL.len(),
        "only {} neutral files were scanned",
        files.len()
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for file in files {
        let literals = string_literals(&std::fs::read_to_string(&file).unwrap());
        let relative = file
            .strip_prefix(root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        let mut found = violations(&literals, &names);
        found.retain(|literal| !COLLISIONS.contains(&(relative.as_str(), *literal)));
        assert!(
            found.is_empty(),
            "{} spells API names {found:?}; read them from the dialect",
            file.display()
        );
    }
}

/// The behavior layer reads its assertion vocabulary from the dialect: no production file there
/// spells an entry, a qualifier or a modifier. The names are deliberately absent from `names()`
/// (`not` is common prose, and a collision exemption for it would be noise), so the boundary
/// carries its own check over the same scan.
#[test]
fn the_behavior_layer_reads_its_assertions_from_the_dialect() {
    let vocabulary: HashSet<&str> = DIALECT
        .assertions
        .iter()
        .flat_map(|entry| {
            std::iter::once(entry.name)
                .chain(std::iter::once(entry.label))
                .chain(entry.qualifiers.iter().copied())
                .chain(entry.modifiers.iter().copied())
        })
        .collect();
    assert!(
        vocabulary.len() >= 5,
        "the dialect declares only {vocabulary:?} assertion vocabulary"
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let files: Vec<_> = neutral_files(root)
        .into_iter()
        .filter(|file| file.to_string_lossy().contains("src/behavior"))
        .collect();
    assert!(
        files.len() >= 2,
        "only {} behavior files were scanned",
        files.len()
    );
    for file in files {
        let literals = string_literals(&std::fs::read_to_string(&file).unwrap());
        let found = violations(&literals, &vocabulary);
        assert!(
            found.is_empty(),
            "{} spells assertion vocabulary {found:?}; read it from the dialect",
            file.display()
        );
    }
}

/// The vocabulary check rejects a planted API name and keeps ordinary escaped prose.
#[test]
fn the_boundary_check_rejects_a_planted_api_name() {
    let names: HashSet<&str> = DIALECT.names().collect();
    let planted = string_literals("let kind = \"beforeEach\"; // \"skip\" in a comment is prose");
    assert_eq!(violations(&planted, &names), ["beforeEach"]);
    let escaped = string_literals(r#"let text = "say \"hi\""; let other = "describe";"#);
    assert_eq!(escaped, ["say \"hi\"", "describe"]);
    assert_eq!(violations(&escaped, &names), ["describe"]);
    assert!(is_unit_test(Path::new("src/lang/tests.rs")));
    assert!(is_unit_test(Path::new(
        "src/framework/vitest/projects/tests/glob_budget.rs"
    )));
    assert!(!is_unit_test(Path::new("src/lang/tree.rs")));
}

/// Where the repository is checked out does not decide which of its files are unit tests.
#[test]
fn a_checkout_under_a_tests_directory_keeps_its_neutral_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("tests").join("checkout");
    for entry in NEUTRAL {
        let path = root.join(entry);
        if entry.ends_with(".rs") {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
        } else {
            std::fs::create_dir_all(&path).unwrap();
            std::fs::write(path.join("code.rs"), "").unwrap();
            std::fs::write(path.join("tests.rs"), "").unwrap();
        }
    }
    let files = neutral_files(&root);
    assert_eq!(files.len(), NEUTRAL.len());
    assert!(files.iter().all(|file| !file.ends_with("tests.rs")));
}

/// Lifecycle vocabulary reaches the boundary check, including custom adapter spellings.
#[test]
fn the_boundary_check_rejects_mock_lifecycle_names() {
    let custom = framework::Dialect {
        mock_lifecycle: &[(
            "customReset",
            framework::MockOperation::InstanceReset(framework::MockReset::Reset),
        )],
        ..DIALECT
    };
    for dialect in [&DIALECT, &custom] {
        let names: HashSet<&str> = dialect.names().collect();
        assert!(!dialect.mock_lifecycle.is_empty());
        for (name, _) in dialect.mock_lifecycle {
            let planted = string_literals(&format!(r#"let operation = "{name}";"#));
            assert_eq!(violations(&planted, &names), [*name]);
        }
        let excluded: Vec<_> = dialect
            .mock_history_path
            .iter()
            .chain(dialect.mock_history_assertions)
            .map(|name| (*name).to_owned())
            .collect();
        assert!(!excluded.is_empty());
        assert_eq!(violations(&excluded, &names), ["mock"]);
    }
}
