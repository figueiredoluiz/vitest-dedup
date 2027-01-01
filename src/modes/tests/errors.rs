//! Existing errors contracts, sharing the same fixture owners.
use super::*;

/// OS-rejected paths remain operational errors at each Git boundary, before any child is started.
#[test]
fn git_process_boundaries_report_os_refusals() {
    let root = Path::new("invalid\0root");
    let error = format!(
        "{:#}",
        listing::visit(
            git_at(root).arg("status"),
            "listing owned paths",
            |_| Ok(())
        )
        .unwrap_err()
    );
    assert!(
        error.contains("failed to run git while listing owned paths"),
        "{error}"
    );
    let error = format!(
        "{:#}",
        ensure_git_repository(root, "--baseline-from-ref").unwrap_err()
    );
    assert!(error.contains("--baseline-from-ref"), "{error}");
    let error = format!(
        "{:#}",
        ensure_not_shallow(root, "--baseline-from-ref").unwrap_err()
    );
    assert!(
        error.contains("failed to determine whether the repository is a shallow clone"),
        "{error}"
    );
    let error = format!(
        "{:#}",
        resolve_commit(root, "HEAD", "--baseline-from-ref").unwrap_err()
    );
    assert!(
        error.contains("failed to resolve the --baseline-from-ref revision"),
        "{error}"
    );
    let error = match BlobReader::spawn(root) {
        Ok(mut reader) => {
            reader.stop();
            panic!("an OS-rejected path cannot start git")
        }
        Err(error) => format!("{error:#}"),
    };
    assert!(
        error.contains("git failed to start reading the base revision's files"),
        "{error}"
    );
}

/// Reading an absent baseline and writing over a directory fail with the selected path named.
#[test]
fn baseline_read_and_write_errors_name_the_destination_and_preserve_it() {
    let directory = tempfile::tempdir().unwrap();
    let missing = directory.path().join("missing-baseline.json");
    let error = format!("{:#}", load_baseline(&missing).unwrap_err());
    assert!(error.contains("reading baseline"), "{error}");
    assert!(error.contains("missing-baseline.json"), "{error}");
    let blocked = directory.path().join("blocked-baseline.json");
    std::fs::create_dir(&blocked).unwrap();
    std::fs::write(blocked.join("sentinel"), b"preserve").unwrap();
    let error = format!("{:#}", write_baseline(&blocked, &[]).unwrap_err());
    assert!(error.contains("writing baseline"), "{error}");
    assert!(error.contains("blocked-baseline.json"), "{error}");
    assert_eq!(
        std::fs::read(blocked.join("sentinel")).unwrap(),
        b"preserve"
    );
}

/// A consumer failure stops revision reads and propagates instead of returning a partial success.
#[test]
fn a_revision_visitor_error_is_propagated_after_the_first_source() {
    let repository = repository_with(&[("a.test.ts", b"first"), ("z.test.ts", b"second")]);
    let mut visited = Vec::new();
    let error = revision_sources(
        repository.path(),
        "HEAD",
        &["**/*.test.ts".to_owned()],
        &[],
        |source| {
            visited.push(source.relative);
            anyhow::bail!("owned visitor failure")
        },
    )
    .unwrap_err();
    assert_eq!(visited, vec![PathBuf::from("a.test.ts")]);
    assert_eq!(error.to_string(), "owned visitor failure");
}

/// A batch process that dies before a request cannot yield an empty successful source.
#[test]
fn a_terminated_batch_child_is_an_error_and_is_reaped() {
    let repository = repository_with(&[("a.test.ts", b"first")]);
    let mut reader = BlobReader::spawn(repository.path()).unwrap();
    reader.child.kill().unwrap();
    let status = reader.child.wait().unwrap();
    assert!(!status.success());
    assert!(reader
        .read("0123456789012345678901234567890123456789")
        .is_err());
    assert!(matches!(reader.child.try_wait(), Ok(Some(_))));
    reader.abort();
}

/// A base tree with no admitted sources completes without calling the visitor or reading a blob.
#[test]
fn an_all_excluded_base_tree_reads_no_sources() {
    let repository = repository_with(&[("a.test.ts", b"first"), ("README.md", b"notes")]);
    let before = BLOB_READS.with(std::cell::Cell::get);
    let mut visited = 0;
    let unread = revision_sources(
        repository.path(),
        "HEAD",
        &["**/*.test.ts".to_owned()],
        &["**/*.test.ts".to_owned()],
        |_| {
            visited += 1;
            Ok(true)
        },
    )
    .unwrap();
    assert_eq!((unread, visited), (0, 0));
    assert_eq!(BLOB_READS.with(std::cell::Cell::get), before);
}

/// A syntactically valid pattern that exceeds the matcher's resource limit is a named error.
#[test]
fn a_glob_compilation_resource_refusal_is_an_operational_error() {
    // 512 KiB of input stays below the config byte limit, but exceeds globset's 10 MiB NFA cap.
    let pattern = "a?".repeat(256 * 1024);
    let error = match compile_revision_globs(&[pattern], "include") {
        Ok(_) => panic!("the oversized matcher must be refused"),
        Err(error) => format!("{error:#}"),
    };
    assert!(
        error.contains("compiling include globs for the base revision read"),
        "{error}"
    );
    assert!(error.contains("error building NFA"), "{error}");
}
