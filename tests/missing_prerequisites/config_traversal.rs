//! The CLI reports the configuration traversal boundary as an incomplete read.

use super::{assert_clean, prerequisites, run, write, Run};
use std::{fs, path::Path};

/// Copy the owned alias fixture before adding each graph size to the temporary project.
fn traversal_project() -> tempfile::TempDir {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures/recall/framework-tsconfig-extends-generated");
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    for path in [
        ".nuxt/tsconfig.json",
        "twin.test.ts",
        "utils/check-a.ts",
        "utils/check-b.ts",
    ] {
        fs::create_dir_all(root.join(path).parent().unwrap()).unwrap();
        fs::copy(fixture.join(path), root.join(path)).unwrap();
    }
    directory
}

/// Check the aggregate refusal without attributing invalidity to the reached file.
fn assert_traversal_refusal(report: &Run) {
    let entries = prerequisites(report);
    assert_eq!(entries.len(), 1, "traversal refusal: {:?}", report.json);
    assert_eq!(entries[0]["kind"], "tsconfig-unreadable");
    assert_eq!(entries[0]["path"], ".nuxt/tsconfig.json");
    assert_eq!(
        entries[0]["fix"],
        "reduce the TypeScript configuration graph"
    );
    // These are the imports of check-a and check-b from twin.test.ts.
    assert_eq!(entries[0]["unresolvedImports"], 2);
    assert!(report.json["findings"].as_array().unwrap().is_empty());
    assert_eq!(report.json["incomplete"], true);
    assert_eq!(report.code, Some(2), "{}", report.stderr);
}

/// Alias-based duplicates stay eligible when the root config and its bases fit in 32 reads.
#[test]
fn tsconfig_traversal_budget_reports_incomplete() {
    let directory = traversal_project();
    let root = directory.path();
    let mut bases = vec!["./.nuxt/tsconfig.json".to_owned()];
    let args = &["--threshold", "100", "--fail-on-incomplete=reads"];
    for base_count in [31, 32] {
        while bases.len() < base_count {
            let path = format!("./base-{}.json", bases.len());
            write(root, &path, "{}");
            bases.push(path);
        }
        write(
            root,
            "tsconfig.json",
            &serde_json::json!({ "extends": bases }).to_string(),
        );
        let report = run(root, args);
        let limits = run(root, &["--threshold", "100", "--fail-on-incomplete=limits"]);
        assert_eq!(report.json["testsAnalyzed"], 2);
        assert_eq!(report.json["unresolvedTests"], 0);
        if base_count == 31 {
            assert_clean(&report);
            assert_eq!(report.json["findings"].as_array().unwrap().len(), 1);
            assert_eq!(report.json["findings"][0]["rule"], "duplicate-test");
            assert_eq!(report.code, Some(0), "{}", report.stderr);
            assert_eq!(limits.code, Some(0), "{}", limits.stderr);
        } else {
            assert_traversal_refusal(&report);
            assert_eq!(
                (
                    limits.code,
                    report.stdout.contains("reached its traversal allowance"),
                ),
                (Some(2), true),
                "limits exit and terminal diagnostic: {}",
                report.stdout
            );
            assert!(!report.stdout.contains("unreadable or invalid"));
        }
    }
}

/// Inherited packages consume a separate manifest budget before their config text loads.
#[test]
fn package_discovery_reports_incomplete_at_the_manifest_budget() {
    let directory = traversal_project();
    let root = directory.path();
    write(root, "package.json", "{}");
    let mut names = vec!["./.nuxt/tsconfig.json".to_owned()];
    let body = r#"{"exports":"./tsconfig.json"}"#;
    let mib = 1024 * 1024;
    for index in 0..8 {
        let name = format!("config-{index}");
        let size = if index == 7 { mib - 2 } else { mib };
        write(
            root,
            &format!("node_modules/{name}/package.json"),
            &[body, &" ".repeat(size - body.len())].concat(),
        );
        write(root, &format!("node_modules/{name}/tsconfig.json"), "{}");
        names.push(name);
    }
    write(
        root,
        "tsconfig.json",
        &serde_json::json!({ "extends": names }).to_string(),
    );
    let complete = run(root, &["--threshold", "100", "--fail-on-incomplete=limits"]);
    assert_eq!(complete.json["testsAnalyzed"], 2);
    assert_clean(&complete);
    assert_eq!(complete.json["findings"].as_array().unwrap().len(), 1);
    assert_eq!(complete.json["findings"][0]["rule"], "duplicate-test");

    let size = mib - 1;
    let denied = "node_modules/config-7/package.json";
    write(
        root,
        denied,
        &[body, &" ".repeat(size - body.len())].concat(),
    );
    for mode in ["--fail-on-incomplete=reads", "--fail-on-incomplete=limits"] {
        let partial = run(root, &["--threshold", "100", mode]);
        let entries = prerequisites(&partial);
        assert_eq!(partial.json["testsAnalyzed"], 2);
        assert_eq!(partial.json["incomplete"], true);
        assert!(partial.json["findings"].as_array().unwrap().is_empty());
        assert_eq!(entries.len(), 1, "{:?}", partial.json);
        assert_eq!(entries[0]["kind"], "tsconfig-unreadable");
        assert_eq!(entries[0]["path"], denied);
        assert_eq!(entries[0]["unresolvedImports"], 2);
        assert_eq!(
            entries[0]["fix"],
            "reduce the TypeScript configuration graph"
        );
        assert_eq!(partial.code, Some(2), "{}", partial.stderr);
    }
}

/// An emission lookup can exhaust the config allowance before any imports are resolved.
#[test]
fn tsconfig_traversal_reports_emission_refusal_without_imports() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write(
        root,
        "view.test.tsx",
        "test('view', () => { expect(<div />).toBeDefined() })",
    );
    let config = root.join("tsconfig.json");
    fs::File::create(&config)
        .unwrap()
        .set_len(8 * 1024 * 1024 + 1)
        .unwrap();
    let args = &["--globals", "--fail-on-incomplete=limits"];
    let refused = run(root, args);
    assert_eq!(refused.json["testsAnalyzed"], 1);
    assert_eq!(refused.json["incomplete"], true);
    let entries = prerequisites(&refused);
    assert_eq!(entries.len(), 1, "{:?}", refused.json);
    assert_eq!(entries[0]["path"], "tsconfig.json");
    assert_eq!(
        entries[0]["fix"],
        "reduce the TypeScript configuration graph"
    );
    assert_eq!(entries[0]["unresolvedImports"], 0);
    assert_eq!(refused.code, Some(2), "{}", refused.stderr);

    write(root, "tsconfig.json", "{}");
    let repaired = run(root, args);
    assert_eq!(repaired.json["testsAnalyzed"], 1);
    assert_clean(&repaired);
    assert_eq!(repaired.code, Some(0), "{}", repaired.stderr);
}

/// An import spelling cannot establish shared setup when the resolver could not load its config.
#[test]
fn tsconfig_traversal_keeps_unproved_imports_out_of_duplicate_keys() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    let tests = "import './setup.js'\nimport { test, expect } from 'vitest'\n\
                 test('doubles an array', () => { expect([1, 2, 3].map(n => n * 2)).toEqual([2, 4, 6]) })\n";
    write(root, "a/doubles.test.ts", tests);
    write(root, "b/doubles.test.ts", tests);
    write(root, "a/setup.js", "console.log('first setup')\n");
    write(root, "b/setup.js", "console.log('second setup')\n");
    let bases: Vec<_> = (0..32)
        .map(|index| {
            let path = format!("./base-{index}.json");
            write(root, &path, "{}");
            path
        })
        .collect();
    write(
        root,
        "tsconfig.json",
        &serde_json::json!({ "extends": bases }).to_string(),
    );
    let args = &["--threshold", "100"];
    let refused = run(root, args);
    assert_eq!(refused.json["testsAnalyzed"], 2);
    assert_eq!(refused.json["incomplete"], true);
    assert!(!has_cross_file_duplicate(&refused), "{:?}", refused.json);

    fs::remove_file(root.join("tsconfig.json")).unwrap();
    let shared = tests.replace("./setup.js", "../shared.js");
    write(root, "shared.js", "console.log('shared setup')\n");
    write(root, "a/doubles.test.ts", &shared);
    write(root, "b/doubles.test.ts", &shared);
    let resolved = run(root, args);
    assert_eq!(resolved.json["testsAnalyzed"], 2);
    assert_clean(&resolved);
    assert!(has_cross_file_duplicate(&resolved), "{:?}", resolved.json);
}

/// Whether two files entered the same comparison group.
fn has_cross_file_duplicate(report: &Run) -> bool {
    report.json["findings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|finding| finding["rule"] == "cross-file-duplicate")
}
