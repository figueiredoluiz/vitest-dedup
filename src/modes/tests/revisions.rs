//! Existing revisions contracts, sharing the same fixture owners.
use super::*;

/// Changed files are reported relative to the analysis root, untracked files included.
#[test]
fn changed_files_are_relative_to_the_root_and_include_untracked_files() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::create_dir_all(root.join("packages/app/src")).unwrap();
    std::fs::write(root.join("packages/app/src/tracked.test.ts"), "before").unwrap();
    std::fs::write(root.join("packages/app/src/untouched.test.ts"), "same").unwrap();
    init_repository(root);
    std::fs::write(root.join("packages/app/src/tracked.test.ts"), "after").unwrap();
    let scoped = root.join("packages/app");
    let tracked = changed_files_since_with_budget(&scoped, "HEAD", None).unwrap();
    assert_eq!(tracked.paths.len(), 1);
    let single = tracked.retained_bytes as u64;
    assert!(single > "src/tracked.test.ts".len() as u64);
    assert_eq!(
        changed_files_since_with_budget(&scoped, "HEAD", Some(single))
            .unwrap()
            .paths,
        tracked.paths
    );
    std::fs::write(root.join("packages/app/src/fresh.test.ts"), "new").unwrap();
    let error = changed_files_since_with_budget(&scoped, "HEAD", Some(single)).unwrap_err();
    assert!(format!("{error:#}").contains("--changed-since path listing exceeds the memory budget"));

    let changed = changed_files_since(&scoped, "HEAD").unwrap();
    assert_eq!(
        changed,
        BTreeSet::from([
            PathBuf::from("src/fresh.test.ts"),
            PathBuf::from("src/tracked.test.ts"),
        ]),
        "paths must be relative to the analysis root, matching a Finding's location path"
    );
    let all = changed_files_since_with_budget(&scoped, "HEAD", None).unwrap();
    assert_eq!(all.paths, changed);
    let exact = all.retained_bytes as u64;
    assert_eq!(
        changed_files_since_with_budget(&scoped, "HEAD", Some(exact))
            .unwrap()
            .paths,
        changed
    );
    assert!(changed_files_since_with_budget(&scoped, "HEAD", Some(exact - 1)).is_err());
}

/// Two listings can observe the same path when its staging state changes between commands.
#[test]
fn repeated_changed_path_fits_an_exact_budget() {
    let mut changed = ChangedFiles::default();
    changed.admit(b"one.ts", None).unwrap();
    let exact = changed.retained_bytes;
    let budget = Some(exact as u64);
    changed.admit(b"one.ts", budget).unwrap();
    assert!(changed.admit(b"two.ts", budget).is_err());
    assert_eq!(changed.paths, BTreeSet::from([PathBuf::from("one.ts")]));
    assert_eq!(changed.retained_bytes, exact);
}

/// A Git listing delivers only complete records, including at the exact byte limit.
#[test]
fn git_listing_record_boundaries() {
    for (input, complete, expected) in [
        (b"a\0bb\0".as_slice(), true, vec![b"a".as_slice(), b"bb"]),
        (b"\0", true, vec![b"".as_slice()]),
        (b"a\0bbb\0", false, vec![b"a".as_slice()]),
        (b"a\0bb", false, vec![b"a".as_slice()]),
    ] {
        let mut records = Vec::new();
        let result = listing::read_records(input, 3, |record| {
            records.push(record.to_owned());
            Ok(())
        });
        assert_eq!(records, expected);
        assert_eq!(result.is_ok(), complete);
    }
}

/// A revision that does not resolve is an error naming `--changed-since`, never an empty set.
#[test]
fn a_missing_revision_is_an_error_not_an_empty_changed_set() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("a.test.ts"), "x").unwrap();
    init_repository(directory.path());

    for revision in ["no-such-ref", "", "  ", "--all"] {
        let error = changed_files_since(directory.path(), revision).unwrap_err();
        let text = format!("{error:#}");
        assert!(
            text.contains("--changed-since"),
            "{revision:?} produced {text:?}"
        );
    }
}

/// The base read returns exactly the committed text of every admitted file, whatever its
/// name, and skips files the classifier or globs decline.
#[test]
fn revision_reads_return_the_committed_text_of_admitted_files() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let mut files = vec![
        ("a.test.ts", "test('a', () => {});\n"),
        ("-dash.test.ts", "test('dash', () => {});\n"),
        ("with space.test.ts", "test('space', () => {});\n"),
        ("nested/b.test.ts", "test('b', () => {});\n"),
    ];
    if cfg!(unix) {
        files.push(("line\nbreak.test.ts", "test('newline', () => {});\n"));
    }
    for (path, content) in &files {
        let full = root.join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, content).unwrap();
    }
    std::fs::write(root.join("notes.md"), "not source").unwrap();
    std::fs::write(root.join("helper.ts"), "export const x = 1;").unwrap();
    init_repository(root);
    std::fs::write(root.join("a.test.ts"), "changed in the working tree").unwrap();

    let mut expected: Vec<_> = files
        .iter()
        .map(|(path, content)| ((*path).to_owned(), (*content).to_owned()))
        .collect();
    expected.sort();
    assert_eq!(read_revision(root), expected);
}

/// An analysis root below the git root reads its own subtree with root-relative paths.
#[test]
fn revision_reads_resolve_paths_from_an_analysis_root_below_the_git_root() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::create_dir_all(root.join("pkg")).unwrap();
    std::fs::write(root.join("pkg/x.test.ts"), "test('x', () => {});\n").unwrap();
    std::fs::write(root.join("x.test.ts"), "test('outer', () => {});\n").unwrap();
    init_repository(root);
    assert_eq!(
        read_revision(&root.join("pkg")),
        vec![("x.test.ts".to_owned(), "test('x', () => {});\n".to_owned())]
    );
}

/// Oversized and non-UTF-8 blobs are skipped; the other files are still read.
#[test]
fn revision_reads_skip_oversized_and_non_utf8_blobs() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::write(root.join("ok.test.ts"), "test('ok', () => {});\n").unwrap();
    std::fs::write(root.join("bytes.test.ts"), [0xff, 0xfe, 0x00]).unwrap();
    let limit = usize::try_from(MAX_REVISION_SOURCE_BYTES).unwrap();
    std::fs::write(root.join("huge.test.ts"), "x".repeat(limit + 1)).unwrap();
    init_repository(root);
    assert_eq!(
        read_revision(root),
        vec![(
            "ok.test.ts".to_owned(),
            "test('ok', () => {});\n".to_owned()
        )]
    );
}

/// A child that floods stderr cannot block: the drain keeps a bounded prefix and reads the
/// rest, so the child exits and `wait()` returns. The watchdog turns a regression into a
/// failure instead of a hung test run.
#[cfg(unix)]
#[test]
fn a_flooding_stderr_is_drained_so_the_child_can_exit() {
    let (done, finished) = std::sync::mpsc::channel();
    #[expect(
        clippy::disallowed_methods,
        reason = "watchdog startup failure may fail the test"
    )]
    std::thread::spawn(move || {
        let mut child = Command::new("sh")
            .args(["-c", "head -c 300000 /dev/zero | tr '\\0' x >&2"])
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let stderr = drain_stderr(child.stderr.take().unwrap()).unwrap();
        let status = child.wait().unwrap();
        let _ = done.send((status.success(), stderr.join().unwrap().len()));
    });
    let (success, kept) = finished
        .recv_timeout(std::time::Duration::from_secs(20))
        .expect("the child exited instead of blocking on a full stderr pipe");
    assert!(success);
    assert_eq!(kept, usize::try_from(MAX_KEPT_STDERR_BYTES).unwrap());
}

/// A failed batch read names the object, and aborting reaps the git process instead of
/// leaving it running. The watchdog turns a cleanup regression (which would otherwise block
/// on the live child) into a failure rather than a hung test run.
#[test]
fn a_failed_blob_read_is_an_error_and_abort_reaps_git() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("a.test.ts"), "x").unwrap();
    init_repository(directory.path());
    let root = directory.path().to_path_buf();
    let (done, finished) = std::sync::mpsc::channel();
    #[expect(
        clippy::disallowed_methods,
        reason = "watchdog startup failure may fail the test"
    )]
    std::thread::spawn(move || {
        let mut reader = BlobReader::spawn(&root).unwrap();
        let missing = "0123456789012345678901234567890123456789";
        let error = format!("{:#}", reader.read(missing).unwrap_err());
        reader.stop();
        let reaped = matches!(reader.child.try_wait(), Ok(Some(_)));
        let _ = done.send((error.contains(missing), reaped));
        let _ = reader.abort();
    });
    let (named, reaped) = finished
        .recv_timeout(std::time::Duration::from_secs(20))
        .expect("the read failed and the process was stopped without blocking");
    assert!(named, "the error names the missing object");
    assert!(reaped, "the git process has exited and been reaped");
}

/// The base read costs a fixed number of git processes, not one per file (P5): spawning one
/// `cat-file` per file made `--baseline-from-ref` take seconds on ordinary repositories.
#[test]
fn revision_reads_spawn_a_fixed_number_of_git_processes() {
    let spawns_for = |count: usize| {
        let directory = tempfile::tempdir().unwrap();
        for index in 0..count {
            std::fs::write(
                directory.path().join(format!("t{index}.test.ts")),
                format!("test('{index}', () => {{}});\n"),
            )
            .unwrap();
        }
        init_repository(directory.path());
        let before = GIT_SPAWNS.with(std::cell::Cell::get);
        assert_eq!(read_revision(directory.path()).len(), count);
        GIT_SPAWNS.with(std::cell::Cell::get) - before
    };
    assert_eq!(
        spawns_for(2),
        spawns_for(30),
        "git processes must not grow with files"
    );
}

/// Changed-file mode outside a Git repository is an error, not an empty set.
#[test]
fn a_directory_outside_any_repository_is_an_error() {
    let directory = tempfile::tempdir().unwrap();
    let error = changed_files_since(directory.path(), "HEAD").unwrap_err();
    assert!(
        format!("{error:#}").contains("requires a Git repository"),
        "{error:#}"
    );
}

#[test]
fn a_shallow_clone_is_an_error_naming_the_fix() {
    let origin = tempfile::tempdir().unwrap();
    std::fs::write(origin.path().join("a.test.ts"), "first").unwrap();
    init_repository(origin.path());
    std::fs::write(origin.path().join("a.test.ts"), "second").unwrap();
    assert!(fixture_git()
        .args(["commit", "-qam", "second"])
        .current_dir(origin.path())
        .status()
        .unwrap()
        .success());

    let clone = tempfile::tempdir().unwrap();
    let target = clone.path().join("shallow");
    assert!(fixture_git()
        .args(["clone", "-q", "--depth", "1", "--no-local"])
        .arg(origin.path())
        .arg(&target)
        .status()
        .unwrap()
        .success());

    let error = changed_files_since(&target, "HEAD").unwrap_err();
    let text = format!("{error:#}");
    assert!(text.contains("shallow clone"), "{text}");
    assert!(text.contains("fetch-depth: 0"), "{text}");
}

/// A git invocation that fails must be an operational error that says which listing failed
/// and carries git's own diagnosis. The alternative -- treating a failed listing as "nothing
/// changed" -- filters every finding away and reports a clean run over a repository nobody
/// looked at, the exact false clean `--changed-since` is documented never to produce.
#[test]
fn a_failing_git_listing_is_an_error_naming_the_listing_and_quoting_git() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("a.test.ts"), "x").unwrap();
    init_repository(directory.path());

    let error = listing::visit(
        git_at(directory.path()).args(["ls-files", "--no-such-option", "-z", "--"]),
        "listing untracked files for --changed-since",
        |_| Ok(()),
    )
    .unwrap_err();
    let text = format!("{error:#}");
    assert!(
        text.contains("git failed while listing untracked files for --changed-since"),
        "the message must name what was being attempted: {text}"
    );
    assert!(
        text.contains("no-such-option"),
        "git's own stderr must survive into the message: {text}"
    );
}

// -- the base-revision read ----------------------------------------------------------------
