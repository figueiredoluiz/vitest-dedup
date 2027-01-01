mod base_failures;
mod base_reads;
mod baseline_limits;
mod baselines;
mod errors;
mod git_context;
mod protocol;
mod revisions;

use super::*;
use crate::model::{Location, Position, Rule, Severity, Span};

/// Create a Git command without inherited repository selectors for owned fixtures.
pub(super) fn fixture_git() -> Command {
    let mut command = Command::new("git");
    for (variable, _) in std::env::vars_os() {
        if variable
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            command.env_remove(variable);
        }
    }
    command
}

/// A committed repository holding exactly `files`, parents created as needed.
pub(crate) fn repository_with(files: &[(&str, &[u8])]) -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    for (name, bytes) in files {
        let path = directory.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
    init_repository(directory.path());
    directory
}

/// Build a mode-test location with a deterministic line-based byte span.
fn location(path: &str, line: u32) -> Location {
    Location {
        path: PathBuf::from(path),
        span: Span {
            start: Position { line, column: 3 },
            end: Position { line, column: 8 },
            start_byte: line * 100,
            end_byte: line * 100 + 5,
        },
    }
}

/// Build a mode-filter finding with participant provenance, default severity and no initial
/// baseline flag.
fn finding(rule: Rule, participants: &[(&str, u32, &str)]) -> Finding {
    Finding {
        registration_files: Vec::new(),
        rule,
        severity: rule.default_severity(),
        message: "identical bodies under an equivalent context".to_owned(),
        locations: participants
            .iter()
            .map(|(path, line, _)| location(path, *line))
            .collect(),
        titles: participants
            .iter()
            .map(|(_, _, title)| (*title).to_owned())
            .collect(),
        inert: participants.iter().map(|_| false).collect(),
        baselined: false,
        covers: None,
        cases: Vec::new(),
    }
}

/// Build a duplicate-test finding with two participants ten lines apart.
fn pair(path: &str, title: &str, line: u32) -> Finding {
    finding(
        Rule::DuplicateTest,
        &[(path, line, title), (path, line + 10, title)],
    )
}

// -- round trip ------------------------------------------------------------------------

/// Initialize the fixture main branch, configure a test identity and commit its current
/// files.
fn init_repository(root: &Path) {
    for arguments in [
        ["init", "-q", "-b", "main"].as_slice(),
        ["config", "user.email", "test@example.com"].as_slice(),
        ["config", "user.name", "Test"].as_slice(),
        ["add", "."].as_slice(),
        ["commit", "-qm", "initial"].as_slice(),
    ] {
        assert!(fixture_git()
            .args(arguments)
            .current_dir(root)
            .status()
            .unwrap()
            .success());
    }
}

/// Reads `root`'s committed test files the way `--baseline-from-ref` does, as sorted
/// `(path, content)` pairs.
fn read_revision(root: &Path) -> Vec<(String, String)> {
    let mut sources: Vec<_> = collect_sources(root, "HEAD", &["**/*.test.ts".to_owned()], &[])
        .unwrap()
        .into_iter()
        .map(|source| {
            (
                source.relative.to_string_lossy().into_owned(),
                source.content,
            )
        })
        .collect();
    sources.sort();
    sources
}

/// `revision_sources` at `HEAD` with the given admission globs.
fn base_read(root: &Path, include: &[&str], exclude: &[&str]) -> Result<Vec<RevisionSource>> {
    let owned = |globs: &[&str]| {
        globs
            .iter()
            .map(|glob| (*glob).to_owned())
            .collect::<Vec<_>>()
    };
    collect_sources(root, "HEAD", &owned(include), &owned(exclude))
}

/// Every source a base read yields, collected in listing order.
fn collect_sources(
    root: &Path,
    revision: &str,
    include: &[String],
    exclude: &[String],
) -> Result<Vec<RevisionSource>> {
    let mut sources = Vec::new();
    revision_sources(root, revision, include, exclude, |source| {
        sources.push(source);
        Ok(true)
    })?;
    Ok(sources)
}

/// The refusal text of a base read that must fail, as the user would see it.
fn base_read_error(root: &Path, include: &[&str], exclude: &[&str]) -> String {
    let error = base_read(root, include, exclude).err();
    format!("{:#}", error.expect("the base read must be refused"))
}

/// A deterministic child speaks only the selected cat-file response, after reading one request.
#[cfg(unix)]
fn protocol_reader(response: &str, diagnostic: &str, status: i32) -> BlobReader {
    let mut child = Command::new("sh")
        .args([
            "-c",
            "read request; printf '%s' \"$2\" >&2; printf '%s' \"$1\"; exit \"$3\"",
            "owned-cat-file",
        ])
        .arg(response)
        .arg(diagnostic)
        .arg(status.to_string())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let input = child.stdin.take();
    let output = std::io::BufReader::new(child.stdout.take().unwrap());
    let stderr = Some(drain_stderr(child.stderr.take().unwrap()).unwrap());
    BlobReader {
        child,
        input,
        output,
        stderr,
    }
}
