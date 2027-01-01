//! Revision refusal paths retain the already-preflighted source contract.
use super::*;

/// Each refusal before any file is read, under the flag's own name: an invalid glob in either
/// list, a revision that is not a commit, and a directory outside any repository.
#[test]
fn a_base_read_refuses_bad_input_before_reading_anything() {
    let repository = repository_with(&[("a.test.ts", b"x")]);
    let root = repository.path();
    let text = base_read_error(root, &["["], &[]);
    assert!(text.contains("invalid include glob pattern `[`"), "{text}");
    assert!(text.contains("base revision read"), "{text}");
    let text = base_read_error(root, &["**/*.test.ts"], &["{"]);
    assert!(text.contains("invalid exclude glob pattern `{`"), "{text}");

    let missing = collect_sources(root, "no-such-ref", &[], &[]).err();
    let text = format!(
        "{:#}",
        missing.expect("an unresolvable revision is refused")
    );
    assert!(
        text.contains("--baseline-from-ref revision `no-such-ref` does not resolve"),
        "{text}"
    );

    let outside = tempfile::tempdir().unwrap();
    let text = format!(
        "{:#}",
        ensure_not_shallow(outside.path(), "--baseline-from-ref").unwrap_err()
    );
    assert!(text.contains("could not determine whether"), "{text}");
}

/// A baseline whose parent directory cannot be created is a named error, not a panic and not
/// a silent no-op: here the would-be parent is an existing regular file.
#[test]
fn a_baseline_that_cannot_create_its_directory_is_an_error_naming_it() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("blocker"), "a file, not a directory").unwrap();
    let path = directory.path().join("blocker/sub/baseline.json");
    let text = format!("{:#}", write_baseline(&path, &[]).unwrap_err());
    assert!(text.contains("creating baseline directory"), "{text}");
}

/// Locate one owned loose object and allow the fixture to remove it on every platform.
fn mutable_loose_object(root: &Path) -> PathBuf {
    let object = fixture_git()
        .args(["rev-parse", "HEAD:z.test.ts"])
        .current_dir(root)
        .output()
        .unwrap();
    assert!(object.status.success());
    let oid = String::from_utf8(object.stdout).unwrap();
    let oid = oid.trim();
    let loose = root.join(".git/objects").join(&oid[..2]).join(&oid[2..]);
    #[cfg(windows)]
    {
        let mut permissions = std::fs::metadata(&loose).unwrap().permissions();
        permissions.set_readonly(false);
        std::fs::set_permissions(&loose, permissions).unwrap();
    }
    loose
}

/// A blob disappearing or corrupting after the listing is an error, with partial reads rejected.
#[test]
fn a_base_blob_changed_after_listing_is_an_error_naming_the_unread_file() {
    for corrupt in [false, true] {
        let repository = repository_with(&[("a.test.ts", b"first"), ("z.test.ts", b"second")]);
        let root = repository.path();
        let (_, indexed) =
            RevisionFiles::load_with_roots(root, "HEAD", None, &["**/*.test.ts".into()], &[])
                .unwrap();
        let loose = mutable_loose_object(root);
        let mut visited = Vec::new();
        let error = revision_sources(root, "HEAD", &["**/*.test.ts".to_owned()], &[], |source| {
            visited.push(source.relative);
            if corrupt {
                // Remove first: loose objects may be read-only on Windows.
                std::fs::remove_file(&loose).unwrap();
                std::fs::write(&loose, b"not a compressed git object").unwrap();
            } else {
                std::fs::remove_file(&loose).unwrap();
            }
            Ok(true)
        })
        .unwrap_err();
        assert_eq!(visited, vec![PathBuf::from("a.test.ts")]);
        let text = format!("{error:#}");
        // Delivery from the preflighted index must give the same error even when Git
        // first learns that the later object disappeared after the preflight finished.
        let indexed_error = indexed.visit(|_| Ok(true)).unwrap_err();
        assert!(
            format!("{indexed_error:#}").contains("git failed while reading base file `z.test.ts`")
        );
        assert!(format!("{indexed_error:#}").contains("unexpected git cat-file answer"));
        visited.clear();
        let unread = indexed
            .visit(|source| {
                visited.push(source.relative);
                Ok(false)
            })
            .unwrap();
        assert_eq!(visited, [PathBuf::from("a.test.ts")]);
        assert_eq!(unread, 1);
        assert!(
            text.contains("git failed while reading base file `z.test.ts`"),
            "{text}"
        );
        assert!(text.contains("unexpected git cat-file answer"), "{text}");
        if corrupt {
            assert!(
                text.contains("error:"),
                "git's corruption diagnostic must survive: {text}"
            );
        }
    }
}
