//! baseline support for the process-level CLI contracts.
use super::*;

/// Record a complete project's baseline and require its successful publication.
pub(super) fn record_baseline(root: &std::path::Path, name: &str) -> std::path::PathBuf {
    let baseline = root.join(name);
    let (code, _, stderr) = run_cli(
        root,
        &[
            "--baseline",
            baseline.to_str().unwrap(),
            "--update-baseline",
        ],
    );
    assert_eq!(code, Some(0), "recording a baseline is not a gate failure");
    assert!(stderr.contains("wrote baseline"), "{stderr}");
    assert!(baseline.is_file());
    baseline
}

/// Isolate a new-finding limit from the severity gate for an existing baseline.
pub(super) fn fail_on_new_code(root: &std::path::Path, baseline: &str, limit: &str) -> Option<i32> {
    run_cli(
        root,
        &[
            "--baseline",
            baseline,
            "--threshold",
            "100",
            "--fail-on-new",
            limit,
        ],
    )
    .0
}

// -- `--changed-since` ------------------------------------------------------------------

/// Run a fixture Git operation after removing inherited repository-path environment
/// variables.
pub(super) fn git(root: &std::path::Path, args: &[&str]) {
    let mut command = std::process::Command::new("git");
    // The same inherited-environment hazard `modes.rs` documents: when this suite runs from a
    // Git hook, `GIT_DIR` and friends outrank `current_dir` and these fixtures would stage
    // themselves into the real repository's index.
    for variable in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_COMMON_DIR",
        "GIT_PREFIX",
        "GIT_CEILING_DIRECTORIES",
    ] {
        command.env_remove(variable);
    }
    let status = command
        .current_dir(root)
        .args(args)
        .status()
        .expect("git must be available to run these tests");
    assert!(status.success(), "git {args:?} failed");
}

/// Initialize and commit the fixture tree with a local test identity on main.
pub(super) fn init_repository(root: &std::path::Path) {
    git(root, &["init", "-q", "-b", "main"]);
    git(root, &["config", "user.email", "test@example.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "initial"]);
}
