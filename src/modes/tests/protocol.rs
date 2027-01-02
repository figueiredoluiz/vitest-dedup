//! Existing protocol contracts, sharing the same fixture owners.
use super::*;

/// EOF, malformed lengths, truncation and missing framing must never become accepted blobs.
#[cfg(unix)]
#[test]
fn malformed_batch_responses_are_errors_and_are_reaped() {
    for (response, message) in [
        ("", "ended before answering"),
        ("object blob nope\n", "invalid digit"),
        ("object blob 3\nx", "failed to fill whole buffer"),
        ("object blob 3\nabc!", "not newline-terminated"),
    ] {
        let mut reader = protocol_reader(response, "owned diagnostic", 0);
        let text = format!("{:#}", reader.read("owned-object").unwrap_err());
        assert!(text.contains(message), "{text}");
        assert_eq!(reader.abort(), "owned diagnostic");
    }
    let mut reader = protocol_reader("object blob 3\nabc\n", "", 0);
    assert_eq!(reader.read("owned-object").unwrap(), b"abc");
    reader.finish().unwrap();
}

/// A closed request stream and a failed child exit are operational errors, even without blobs.
#[cfg(unix)]
#[test]
fn a_closed_batch_input_or_failed_exit_is_an_error() {
    let mut reader = protocol_reader("", "", 0);
    reader.input = None;
    assert!(reader
        .read("owned-object")
        .unwrap_err()
        .to_string()
        .contains("input is closed"));
    reader.abort();
    let reader = protocol_reader("", "owned failure", 7);
    let text = format!("{:#}", reader.finish().unwrap_err());
    assert!(text.contains("git failed while reading"), "{text}");
    assert!(text.contains("owned failure"), "{text}");
}

/// A commit whose tree is unavailable must fail both revision modes instead of yielding no files.
#[test]
fn revision_modes_reject_a_commit_with_a_missing_tree() {
    use std::io::Write;
    let repository = repository_with(&[("a.test.ts", b"first")]);
    let root = repository.path();
    let commit = fixture_git()
        .args(["cat-file", "commit", "HEAD"])
        .current_dir(root)
        .output()
        .unwrap();
    assert!(commit.status.success());
    let commit = String::from_utf8(commit.stdout).unwrap();
    let (tree, body) = commit.split_once('\n').unwrap();
    let width = tree.strip_prefix("tree ").unwrap().len();
    let damaged = format!("tree {}\n{body}", "0".repeat(width));
    let mut child = fixture_git()
        .args(["hash-object", "-t", "commit", "-w", "--stdin"])
        .current_dir(root)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(damaged.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let oid = String::from_utf8(output.stdout).unwrap();
    let mut visits = 0;
    let text = format!(
        "{:#}",
        revision_sources(root, oid.trim(), &["**/*.test.ts".to_owned()], &[], |_| {
            visits += 1;
            Ok(true)
        })
        .unwrap_err()
    );
    assert_eq!(visits, 0);
    assert!(
        text.contains("git failed while listing the base revision's files"),
        "{text}"
    );
    assert!(text.contains("not a tree object"), "{text}");
    let text = format!("{:#}", changed_files_since(root, oid.trim()).unwrap_err());
    assert!(text.contains("listing files changed since"), "{text}");
}

/// Baseline creation makes nested directories and records the exact accepted finding count.
#[test]
fn baseline_creation_supports_nested_missing_directories() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("missing/nested/baseline.json");
    let finding = finding(
        Rule::DuplicateTest,
        &[("a.test.ts", 1, "a"), ("a.test.ts", 2, "b")],
    );
    let update = write_baseline(&path, &[finding]).unwrap();
    assert_eq!((update.recorded, update.added, update.removed), (1, 1, 0));
    assert_eq!(load_baseline(&path).unwrap().total(), 1);
}
