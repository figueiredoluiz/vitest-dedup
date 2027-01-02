//! Component boundaries and lexical fallbacks through the confinement owner.
use super::*;

/// A shared text prefix never makes a sibling part of the analysis root.
#[test]
fn common_name_prefix_is_not_a_path_component() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("root");
    let sibling = directory.path().join("root-other");
    std::fs::create_dir_all(root.join("inside")).unwrap();
    std::fs::create_dir_all(&sibling).unwrap();
    assert!(matches!(
        confine(&root, &root.join("inside")),
        Confinement::Inside(_)
    ));
    assert_eq!(confine(&root, &sibling), Confinement::Outside);
    assert_eq!(
        confine(&root, &sibling.join("missing")),
        Confinement::Outside
    );
}

/// Relative paths without an existing prefix keep traversal instead of pretending to resolve it.
#[test]
fn lexical_normalization_preserves_relative_escape() {
    assert_eq!(
        normalize_lexically(Path::new("./a/../b")),
        PathBuf::from("b")
    );
    assert_eq!(
        normalize_lexically(Path::new("../../a/../b")),
        PathBuf::from("../../b")
    );
    assert_eq!(soft_canonicalize(Path::new("")), PathBuf::new());
}

/// Traversal at the filesystem root cannot manufacture a parent above that root.
#[cfg(unix)]
#[test]
fn lexical_parent_at_root_stays_at_root() {
    assert_eq!(
        normalize_lexically(Path::new("/../../a/../b")),
        PathBuf::from("/b")
    );
    assert_eq!(normalize_lexically(Path::new("/..")), PathBuf::from("/"));
}
