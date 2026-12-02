//! Streaming NUL-delimited path and tree listings from Git.
use super::{drain_stderr, terminal_safe};
use anyhow::{bail, Context, Result};
use std::io::{BufRead, BufReader, Read};
use std::process::{Child, ChildStderr, Command, Stdio};
use std::thread::JoinHandle;

/// Includes the terminating NUL and accommodates supported OS path lengths and tree headers.
const MAX_ENTRY_BYTES: u64 = 128 * 1024;

#[cfg(test)]
thread_local! {
    /// Complete records delivered on this thread, including those scanned at preflight.
    pub(super) static RECORDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Deliver one complete record at a time and reuse the scratch allocation between records.
pub(super) fn read_records(
    mut input: impl BufRead,
    limit: u64,
    mut visit: impl FnMut(&[u8]) -> Result<()>,
) -> Result<()> {
    let mut entry = Vec::new();
    loop {
        entry.clear();
        if (&mut input).take(limit + 1).read_until(0, &mut entry)? == 0 {
            return Ok(());
        }
        if entry.len() as u64 > limit || entry.pop() != Some(0) {
            bail!("Git listing entry exceeds the path byte limit or is unterminated");
        }
        #[cfg(test)]
        RECORDS.set(RECORDS.get() + 1);
        visit(&entry)?;
    }
}

/// Stream stdout while draining bounded diagnostics. On early refusal, stop and reap Git.
pub(super) fn visit(
    command: &mut Command,
    what: &str,
    visit: impl FnMut(&[u8]) -> Result<()>,
) -> Result<()> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("failed to run git while {what}"))?;
    read_listing(&mut child, what, visit, drain_stderr)
}

/// Consume the two pipes of a started process and reap it even if its reader cannot start.
fn read_listing(
    child: &mut Child,
    what: &str,
    visit: impl FnMut(&[u8]) -> Result<()>,
    start_reader: impl FnOnce(ChildStderr) -> std::io::Result<JoinHandle<String>>,
) -> Result<()> {
    let listing = Listing(child);
    let stderr = start_reader(
        listing
            .0
            .stderr
            .take()
            .context("listing stderr is missing")?,
    )
    .with_context(|| format!("starting git stderr reader while {what}"))?;
    let pipe = listing
        .0
        .stdout
        .take()
        .context("listing stdout is missing")?;
    let parsed = read_records(BufReader::new(pipe), MAX_ENTRY_BYTES, visit);
    if parsed.is_err() {
        let _ = listing.0.kill();
    }
    let status = listing.0.wait()?;
    let said = stderr.join().unwrap_or_default();
    parsed?;
    if !status.success() {
        bail!("git failed while {what}: {}", terminal_safe(said.trim()));
    }
    Ok(())
}

/// Reap a listing abandoned by a parse, budget, or I/O error.
struct Listing<'a>(&'a mut Child);

impl Drop for Listing<'_> {
    /// Never leave a listing child behind after an early return.
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None)) {
            let _ = self.0.kill();
        }
        let _ = self.0.wait();
    }
}

#[cfg(test)]
mod tests;
