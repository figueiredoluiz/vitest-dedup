//! Render the already-recorded root globals decision.
use crate::diagnostics::Sanitized;
use std::io::{self, Write};
use std::path::Path;

/// Render the detector's recorded decision without reading configuration or environment.
pub(super) fn write(
    stderr: &mut dyn Write,
    detection: vitest_dedup::vitest_config::GlobalsDetection,
    analysis_root: &Path,
) -> io::Result<bool> {
    use vitest_dedup::vitest_config::GlobalsDetection;
    Ok(match detection {
        GlobalsDetection::Enabled {
            config: globals_config,
        } => {
            // `globals_config` is a path read out of the analyzed repository, not something
            // this tool generated -- sanitize it before it reaches the terminal, and
            // relativize it against the analysis root like every other diagnostic path
            // (S12): absolute here would differ every checkout.
            writeln!(
                stderr,
                "vitest-dedup: {} sets `test.globals = true`; analyzing ambient declarations.",
                crate::diagnostic_path(&globals_config, analysis_root)
            )?;
            true
        }
        GlobalsDetection::Disabled { .. } => false,
        // Conservative by design. Guessing `Enabled` would invent findings in Playwright and
        // Jest files; guessing `Disabled` silently analyzes nothing. The zero-test check below
        // is what stops the second failure from looking like success.
        // Only worth saying when there was something to read and it was inconclusive. A
        // project with no Vitest config at all is the ordinary case for a plain library, and
        // announcing it on every run is noise that trains people to ignore the channel the
        // genuinely important warnings use. The zero-test guard below is what catches the
        // case where this silence would have been wrong.
        GlobalsDetection::Unknown { reason } if reason.starts_with("no vitest.config") => false,
        GlobalsDetection::Unknown { reason } => {
            // `reason` may echo back filesystem-derived text (a path, a parse error); sanitize
            // it for the same reason as the branch above.
            writeln!(
                stderr,
                "vitest-dedup: could not determine `test.globals` ({}).",
                Sanitized::new(&reason)
            )?;
            false
        }
        // `GlobalsDetection` is `#[non_exhaustive]`, so a future variant must not silently
        // become "enabled". Anything unrecognized is treated as the conservative case.
        _ => false,
    })
}
