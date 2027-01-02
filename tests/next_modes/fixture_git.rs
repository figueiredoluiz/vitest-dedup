//! Real fixture commands cannot inherit a different repository or configuration.
use super::*;

/// Create one commit in the supplied owned repository.
fn commit(root: &Path, run: impl Fn(&[&str]) -> std::process::Output) {
    run(&["init", "-q"]);
    run(&["config", "user.name", "Owned fixture"]);
    run(&["config", "user.email", "owned@example.invalid"]);
    std::fs::write(root.join("owned.txt"), "owned fixture").unwrap();
    run(&["add", "owned.txt"]);
    run(&["commit", "-qm", "test(fixture): record owned source"]);
}

/// All inherited location/object/configuration routes point at a different owned repository.
fn polluted_environment(
    directory: &Path,
    outer: &Path,
) -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    [
        ("GIT_DIR", directory.to_path_buf()),
        ("GIT_WORK_TREE", outer.to_path_buf()),
        ("GIT_INDEX_FILE", directory.join("index")),
        ("GIT_COMMON_DIR", directory.to_path_buf()),
        ("GIT_OBJECT_DIRECTORY", directory.join("objects")),
        (
            "GIT_ALTERNATE_OBJECT_DIRECTORIES",
            directory.join("objects"),
        ),
        ("GIT_CONFIG", directory.join("config")),
        ("GIT_CONFIG_GLOBAL", directory.join("config")),
    ]
    .into_iter()
    .map(|(key, value)| (key.into(), value.into_os_string()))
    .collect()
}

#[test]
fn fixture_git_policy_strips_location_object_and_configuration_overrides() {
    let outer = tempfile::tempdir().unwrap();
    let inner = tempfile::tempdir().unwrap();
    commit(outer.path(), |args| git(outer.path(), args));
    let directory = outer.path().join(".git");
    let before: Vec<_> = ["config", "index", "HEAD"]
        .map(|name| (name, std::fs::read(directory.join(name)).unwrap()))
        .into();
    let head = git(outer.path(), &["rev-parse", "HEAD"]).stdout;
    let pollution = polluted_environment(&directory, outer.path());
    commit(inner.path(), |args| {
        let environment = std::env::vars_os().chain(pollution.iter().cloned());
        let output = fixture_git::command_with_environment(inner.path(), environment)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        output
    });
    for (name, bytes) in before {
        assert_eq!(
            std::fs::read(directory.join(name)).unwrap(),
            bytes,
            "caller {name}"
        );
    }
    assert_eq!(git(outer.path(), &["rev-parse", "HEAD"]).stdout, head);
    assert_eq!(git(inner.path(), &["ls-files"]).stdout, b"owned.txt\n");
    assert_eq!(
        git(inner.path(), &["rev-list", "--count", "HEAD"]).stdout,
        b"1\n"
    );
}
