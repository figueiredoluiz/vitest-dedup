use super::*;

/// Failure to start the diagnostic reader must preserve its cause and stop the active listing.
#[test]
fn reader_start_refusal_reaps_the_child_before_returning() {
    let mut child = Command::new("git")
        .args(["hash-object", "--stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    assert!(child.try_wait().unwrap().is_none());
    let error = read_listing(
        &mut child,
        "listing changed files",
        |_| panic!("a failed reader cannot deliver a record"),
        |_| Err(std::io::Error::other("reader unavailable")),
    )
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "starting git stderr reader while listing changed files"
    );
    assert_eq!(error.root_cause().to_string(), "reader unavailable");
    assert!(child
        .try_wait()
        .unwrap()
        .is_some_and(|exit| !exit.success()));
}
