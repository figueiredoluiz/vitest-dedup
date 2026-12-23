//! paths CLI unit contracts.
use super::*;

/// Every path a human reads is spelled with `/`, whatever platform produced it.
///
/// `.display()` renders the platform separator, so stderr said `src\broken.test.ts` on Windows
/// while every reporter in the same run said `src/broken.test.ts`. That is what failed
/// `stderr_diagnostic_paths_are_relativized_against_the_analysis_root` on windows-latest and
/// nowhere else.
///
/// Only the NORMALIZATION is asserted here, not the stripping, and the reason is worth
/// recording: `std::path` parses separators per platform, so a hand-built `D:\a\repo\...` is a
/// single component on Unix and `strip_prefix` refuses it. A first version of this test tried
/// to simulate Windows path parsing on macOS and failed with
/// `left: "D:/a/repo/src/broken.test.ts"` — the normalization worked, the stripping could not.
/// Faking the platform is not available; the strip half is covered on windows-latest by
/// `stderr_diagnostic_paths_are_relativized_against_the_analysis_root`, which is the test that
/// caught this.
///
/// The case below answers the same portably: a path the root does not prefix comes through
/// unstripped, so what is left to observe is exactly the separator replacement, and it reads
/// the same on every platform.
///
/// On Unix a backslash is a legal filename character, so this normalization is lossy there —
/// deliberately, and not a new decision: `report_safe_path` and `analysis.rs`'s
/// `forward_slash_key` already make it, the latter's doc explaining that otherwise determinism
/// becomes platform-dependent. stderr was simply the one surface left out of that convention.
#[test]
fn a_displayed_path_uses_forward_slashes_on_every_platform() {
    assert_eq!(
        display_relative(
            std::path::Path::new(r"a\b.test.ts"),
            std::path::Path::new("/elsewhere")
        ),
        "a/b.test.ts",
        "stderr must spell a separator the way every reporter in the same run spells it"
    );
    assert_eq!(
        display_relative(
            std::path::Path::new("/repo/src/thing.test.ts"),
            std::path::Path::new("/repo")
        ),
        "src/thing.test.ts",
        "and the ordinary case still strips the root"
    );
}

/// Regression fixture for CLI reporting: relativize test path strips the root for a path
/// beneath it.
#[test]
fn relativize_test_path_strips_the_root_for_a_path_beneath_it() {
    let root = std::path::Path::new("/repo/analysis-root");
    let path = root.join("src/thing.test.ts");
    assert_eq!(
        relativize_test_path(&path, root),
        std::path::PathBuf::from("src/thing.test.ts")
    );
}

/// A path on another Windows drive keeps its absolute identity.
#[cfg(windows)]
#[test]
fn relativize_test_path_keeps_the_absolute_path_for_a_path_on_another_drive() {
    let root = std::path::Path::new(r"C:\repo");
    let path = std::path::Path::new(r"D:\data\thing.test.ts");
    assert_eq!(
        relativize_test_path(path, root),
        std::path::PathBuf::from(r"D:\data\thing.test.ts"),
        "no relative form exists across volumes; the absolute path is the honest answer"
    );
}

/// Regression fixture for CLI reporting: relativize test path strips an existing verbatim
/// prefix mismatch.
#[cfg(windows)]
#[test]
fn relativize_test_path_strips_an_existing_verbatim_prefix_mismatch() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::create_dir(root.join("src")).unwrap();
    let ordinary = root.join("src/thing.test.ts");
    std::fs::write(&ordinary, "// source").unwrap();
    let verbatim = ordinary.canonicalize().unwrap();
    assert_ne!(
        ordinary, verbatim,
        "the fixture needs two Windows spellings"
    );
    assert_eq!(
        relativize_test_path(&verbatim, root),
        std::path::PathBuf::from(r"src\thing.test.ts"),
        "equivalent existing paths must remain root-relative"
    );
}

/// Regression fixture for CLI reporting: relativize test path keeps a missing verbatim path
/// unchanged.
#[cfg(windows)]
#[test]
fn relativize_test_path_keeps_a_missing_verbatim_path_unchanged() {
    let root = std::path::Path::new(r"C:\repo");
    let missing = std::path::Path::new(r"\\?\C:\repo\missing.test.ts");
    assert_eq!(relativize_test_path(missing, root), missing);
}

/// Regression fixture for CLI reporting: relativize test path strips a matching unc share
/// root.
#[cfg(windows)]
#[test]
fn relativize_test_path_strips_a_matching_unc_share_root() {
    let root = std::path::Path::new(r"\\server\share\repo");
    let path = std::path::Path::new(r"\\server\share\repo\src\thing.test.ts");
    assert_eq!(
        relativize_test_path(path, root),
        std::path::PathBuf::from(r"src\thing.test.ts"),
        "a path on the same share strips like any other prefix"
    );
    let other_share = std::path::Path::new(r"\\server\other\thing.test.ts");
    assert_eq!(
        relativize_test_path(other_share, root),
        std::path::PathBuf::from(r"\\server\other\thing.test.ts"),
        "a different share cannot be stripped to this root"
    );
}

/// Regression fixture for CLI reporting: relativize test path forwards whatever the
/// platform cannot strip.
#[test]
fn relativize_test_path_forwards_whatever_the_platform_cannot_strip() {
    // Platform-neutral statement of the contract, exercised with the Windows-shaped strings
    // as ordinary (non-separator) bytes on Unix: a path the root does not prefix arrives
    // verbatim. Windows asserts the real semantics above; this asserts the shape of the
    // answer everywhere else.
    if cfg!(windows) {
        return;
    }
    let root = std::path::Path::new("C:\\repo");
    let path = std::path::Path::new("D:\\data\\thing.test.ts");
    assert_eq!(
        relativize_test_path(path, root),
        std::path::PathBuf::from("D:\\data\\thing.test.ts"),
    );
}

/// A path outside `root` -- reachable in principle via a symlink that resolves outside
/// the analysis root, see this function's doc comment for why discovery does not exercise this
/// today -- must keep its absolute form rather than being silently dropped or mangled.
#[cfg(unix)]
#[test]
fn relativize_test_path_keeps_the_absolute_path_for_a_symlink_escaping_root() {
    use std::os::unix::fs::symlink;

    let workdir = tempfile::tempdir().unwrap();
    let root = workdir.path().join("root");
    let outside = workdir.path().join("outside");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    let target = outside.join("escaped.test.ts");
    std::fs::write(&target, "// outside the analysis root").unwrap();
    let link = root.join("link.test.ts");
    symlink(&target, &link).unwrap();

    // Canonicalizing the symlink is what a real frontend path would carry (the frontend reads
    // through the link to the file it points at), and matches how `Config::load` canonicalizes
    // `root` itself before this function ever runs.
    let resolved = link.canonicalize().unwrap();
    let canonical_root = root.canonicalize().unwrap();

    assert!(
        !resolved.starts_with(&canonical_root),
        "sanity: the symlink must actually resolve outside root, or this test proves nothing"
    );
    assert_eq!(
        relativize_test_path(&resolved, &canonical_root),
        resolved,
        "a path outside root must be reported unchanged (absolute), never dropped or truncated"
    );
}
