//! Bounded reads of package metadata shared by resolution, proofs and prerequisite advice.

use std::io::{self, Read};
use std::path::Path;

/// Largest supported package manifest, including whitespace.
pub(crate) const MAX_BYTES: u64 = 1024 * 1024;

/// Reads a UTF-8 regular manifest, following links to regular files only.
pub(crate) fn read(path: &Path) -> io::Result<String> {
    let mut bytes = Vec::new();
    read_regular_bytes(path, MAX_BYTES, "package manifest", &mut bytes)
        .and_then(|()| {
            String::from_utf8(bytes)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
        })
        .map_err(|error| manifest_error(path, error))
}

/// Convert a bounded read failure into the established manifest error.
pub(crate) fn manifest_error(path: &Path, error: io::Error) -> io::Error {
    match error.kind() {
        io::ErrorKind::FileTooLarge => io::Error::new(io::ErrorKind::InvalidData, error),
        // A dangling manifest cannot justify falling back to another package.
        io::ErrorKind::NotFound if std::fs::symlink_metadata(path).is_ok() => io::Error::new(
            io::ErrorKind::InvalidData,
            "unreadable package manifest link",
        ),
        _ => error,
    }
}

/// Read regular metadata within the allowance, retaining any bytes read before an I/O failure.
pub(crate) fn read_regular_bytes(
    path: &Path,
    limit: u64,
    description: &str,
    bytes: &mut Vec<u8>,
) -> io::Result<()> {
    admit(&std::fs::metadata(path)?, limit, description)?;
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // The path may become a FIFO after metadata was checked. Regular files ignore this flag.
        options.custom_flags(libc::O_NONBLOCK);
    }
    let file = options.open(path)?;
    admit(&file.metadata()?, limit, description)?;
    file.take(limit.saturating_add(1)).read_to_end(bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::Error::new(
            io::ErrorKind::FileTooLarge,
            format!("{description} exceeds {}", display_limit(limit)),
        ));
    }
    Ok(())
}

/// Check both the path and the opened handle before reading their data.
fn admit(metadata: &std::fs::Metadata, limit: u64, description: &str) -> io::Result<()> {
    let kind = if !metadata.is_file() {
        io::ErrorKind::InvalidData
    } else if metadata.len() > limit {
        io::ErrorKind::FileTooLarge
    } else {
        return Ok(());
    };
    Err(io::Error::new(
        kind,
        format!(
            "{description} must be a regular file of at most {}",
            display_limit(limit)
        ),
    ))
}

/// Preserve the established display for the package manifest byte limit.
fn display_limit(limit: u64) -> String {
    if limit == MAX_BYTES {
        "1 MiB".to_owned()
    } else {
        format!("{limit} bytes")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// Exact admission boundaries retain whitespace and reject oversized or non-text metadata.
    #[test]
    fn manifest_admission_is_bounded_and_regular() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("package.json");
        assert_eq!(read(&path).unwrap_err().kind(), io::ErrorKind::NotFound);
        fs::write(&path, " ".repeat(MAX_BYTES as usize)).unwrap();
        assert_eq!(read(&path).unwrap().len(), MAX_BYTES as usize);
        fs::write(&path, " ".repeat(MAX_BYTES as usize + 1)).unwrap();
        assert_eq!(read(&path).unwrap_err().kind(), io::ErrorKind::InvalidData);
        fs::write(&path, [0xff]).unwrap();
        assert_eq!(read(&path).unwrap_err().kind(), io::ErrorKind::InvalidData);
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert_eq!(read(&path).unwrap_err().kind(), io::ErrorKind::InvalidData);
    }

    /// Package links remain supported while links to special or missing targets stay refused.
    #[cfg(unix)]
    #[test]
    fn manifest_links_follow_only_regular_targets() {
        use std::os::unix::fs::symlink;
        let directory = tempfile::tempdir().unwrap();
        let target = directory.path().join("target");
        let path = directory.path().join("package.json");
        symlink(&target, &path).unwrap();
        assert_eq!(read(&path).unwrap_err().kind(), io::ErrorKind::InvalidData);
        fs::write(&target, "{}").unwrap();
        assert_eq!(read(&path).unwrap(), "{}");
        fs::remove_file(&target).unwrap();
        symlink("/dev/null", &target).unwrap();
        assert_eq!(read(&path).unwrap_err().kind(), io::ErrorKind::InvalidData);
        fs::remove_file(&target).unwrap();
        assert!(std::process::Command::new("mkfifo")
            .arg(&target)
            .status()
            .unwrap()
            .success());
        assert_eq!(read(&path).unwrap_err().kind(), io::ErrorKind::InvalidData);
    }
}
