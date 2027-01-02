//! Existing base reads contracts, sharing the same fixture owners.
use super::*;

/// Admission is the classifier AND the globs: a non-source file and an excluded source file
/// are both skipped, silently, and only the admitted paths come back, relative to the root.
#[test]
fn a_base_read_admits_only_source_files_the_globs_allow() {
    let repository = repository_with(&[
        ("a.test.ts", b"one"),
        ("notes.md", b"not source"),
        ("skipped.test.ts", b"excluded by glob"),
        ("nested/b.test.ts", b"two"),
    ]);
    let sources = base_read(repository.path(), &["**/*.test.ts"], &["skipped.*"]).unwrap();
    let relatives: BTreeSet<_> = sources.iter().map(|s| s.relative.clone()).collect();
    assert_eq!(
        relatives,
        BTreeSet::from([
            PathBuf::from("a.test.ts"),
            PathBuf::from("nested/b.test.ts")
        ])
    );
    assert_eq!(sources.len(), 2, "no source is listed twice");
}

/// The base pass admits what discovery admits: a single `*` stays within one directory in
/// include and exclude alike, `**` recurses, and a leading `./` is stripped.
#[test]
fn a_base_read_admits_what_discovery_admits() {
    let repository = repository_with(&[("src/a.test.ts", b"a"), ("src/deep/b.test.ts", b"b")]);
    let root = repository.path();
    let admitted = |include: &[&str], exclude: &[&str]| -> BTreeSet<PathBuf> {
        base_read(root, include, exclude)
            .unwrap()
            .into_iter()
            .map(|source| source.relative)
            .collect()
    };
    let direct = BTreeSet::from([PathBuf::from("src/a.test.ts")]);
    let nested = BTreeSet::from([PathBuf::from("src/deep/b.test.ts")]);
    let both: BTreeSet<_> = direct.union(&nested).cloned().collect();
    assert_eq!(admitted(&["src/*.test.ts"], &[]), direct);
    assert_eq!(admitted(&["src/**/*.test.ts"], &[]), both);
    assert_eq!(admitted(&["./src/**/*.test.ts"], &[]), both);
    assert_eq!(admitted(&["src/**/*.test.ts"], &["src/*.test.ts"]), nested);
}

/// A blob over the byte cap and a blob that is not UTF-8 each cost a skip, never an error
/// and never the rest of the read: the neighbouring file is still returned.
#[test]
fn an_oversized_or_non_utf8_base_blob_is_skipped_and_the_rest_is_read() {
    let oversized = vec![b'a'; MAX_REVISION_SOURCE_BYTES as usize + 1];
    let repository = repository_with(&[
        ("big.test.ts", oversized.as_slice()),
        ("binary.test.ts", &[0xff, 0xfe, 0xfd]),
        ("ok.test.ts", b"fine"),
    ]);
    let sources = base_read(repository.path(), &["**/*.test.ts"], &[]).unwrap();
    let [only] = &sources[..] else {
        panic!("exactly the readable file survives, got {}", sources.len());
    };
    assert_eq!(only.relative, PathBuf::from("ok.test.ts"));
    assert_eq!(only.content, "fine");
}

/// A tree entry whose blob cannot be read (a submodule is listed by `ls-tree -r` as a commit,
/// not a blob) is an operational error naming the file and quoting git, not a silent gap in
/// the base report that would make the gate more lenient than it claims.
#[test]
fn an_unreadable_base_entry_is_an_error_naming_the_file_and_quoting_git() {
    let repository = repository_with(&[("a.test.ts", b"x")]);
    let root = repository.path();
    let head = fixture_git()
        .args(["rev-parse", "HEAD"])
        .current_dir(root)
        .output()
        .unwrap();
    let commit = String::from_utf8(head.stdout).unwrap().trim().to_owned();
    for arguments in [
        vec![
            "update-index",
            "--add",
            "--cacheinfo",
            "160000",
            &commit,
            "vendor.test.ts",
        ],
        vec!["commit", "-qm", "gitlink"],
    ] {
        assert!(fixture_git()
            .args(arguments)
            .current_dir(root)
            .status()
            .unwrap()
            .success());
    }
    let text = base_read_error(root, &["**/*.test.ts"], &[]);
    assert!(
        text.contains("git failed while reading base file `vendor.test.ts`"),
        "{text}"
    );
}

/// Each delivery reads one new record after preflight, in the order Git lists the paths.
#[test]
fn revision_source_callbacks_interleave_with_listing_reads() {
    let repository = repository_with(&[("a/b.test.ts", b"nested"), ("a.b.test.ts", b"first")]);
    let (_, roots) = RevisionFiles::load_with_roots(
        repository.path(),
        "HEAD",
        None,
        &["**/*.test.ts".into()],
        &[],
    )
    .unwrap();
    let before = listing::RECORDS.get();
    let mut seen = Vec::new();
    let unread = roots
        .visit(|source| {
            seen.push((source.relative, listing::RECORDS.get() - before));
            Ok(true)
        })
        .unwrap();
    assert_eq!(unread, 0);
    assert_eq!(
        seen,
        [
            (PathBuf::from("a.b.test.ts"), 1),
            (PathBuf::from("a/b.test.ts"), 2)
        ]
    );
}

/// A visitor that stops reads no further blob, and a non-blob entry past the stop still fails
/// the read: stopping early must not make the gate more lenient.
#[test]
fn a_stopped_base_read_reads_no_further_blob_but_still_refuses_a_gitlink() {
    let repository = repository_with(&[
        ("a.test.ts", b"a"),
        ("b.test.ts", b"b"),
        ("c.test.ts", b"c"),
    ]);
    let root = repository.path();
    let include = ["**/*.test.ts".to_owned()];
    let before = BLOB_READS.with(std::cell::Cell::get);
    let mut visited = Vec::new();
    let unread = revision_sources(root, "HEAD", &include, &[], |source| {
        visited.push(source.relative);
        Ok(false)
    })
    .unwrap();
    assert_eq!(visited, [PathBuf::from("a.test.ts")]);
    assert_eq!(unread, 2);
    assert_eq!(BLOB_READS.with(std::cell::Cell::get) - before, 1);

    let head = fixture_git()
        .args(["rev-parse", "HEAD"])
        .current_dir(root)
        .output()
        .unwrap();
    let commit = String::from_utf8(head.stdout).unwrap().trim().to_owned();
    for arguments in [
        vec![
            "update-index",
            "--add",
            "--cacheinfo",
            "160000",
            &commit,
            "z.test.ts",
        ],
        vec!["commit", "-qm", "gitlink"],
    ] {
        assert!(fixture_git()
            .args(arguments)
            .current_dir(root)
            .status()
            .unwrap()
            .success());
    }
    let stopped = revision_sources(root, "HEAD", &include, &[], |_| Ok(false));
    assert!(
        format!("{:#}", stopped.expect_err("the gitlink is still refused")).contains("`z.test.ts`")
    );
}

/// Preflight and delivery use the same subtree even if a library caller changes directory.
#[test]
fn revision_roots_keep_the_preflight_directory() {
    const CHILD: &str = "VITEST_DEDUP_TEST_REVISION_ROOT_CWD";
    if std::env::var_os(CHILD).is_some() {
        let (_, roots) = RevisionFiles::load_with_roots(
            Path::new("."),
            "HEAD",
            None,
            &["**/*.test.ts".into()],
            &[],
        )
        .unwrap();
        std::env::set_current_dir("nested").unwrap();
        let mut contents = Vec::new();
        let unread = roots
            .visit(|source| {
                contents.push((source.relative, source.content));
                Ok(true)
            })
            .unwrap();
        assert_eq!(unread, 0);
        assert_eq!(
            contents,
            [
                ("nested/run.test.ts".into(), "nested".into()),
                ("run.test.ts".into(), "root".into()),
            ]
        );
        return;
    }
    // A private test process keeps the directory change isolated from parallel tests.
    let repo = repository_with(&[("run.test.ts", b"root"), ("nested/run.test.ts", b"nested")]);
    // This path only re-enters the test harness; it is never used for a security decision.
    // nosemgrep: rust.lang.security.current-exe.current-exe
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "modes::tests::base_reads::revision_roots_keep_the_preflight_directory",
        ])
        .env(CHILD, "1")
        .current_dir(repo.path())
        .output()
        .unwrap();
    let result = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && result.contains("1 passed"),
        "{result}"
    );
}
