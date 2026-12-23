//! Explicit file-baseline adoption after the analysis outcome is complete.
use anyhow::Result;
use std::io::Write;
use vitest_dedup::cli::ParsedArgs;
use vitest_dedup::model::AnalysisResult;

/// Publish a requested complete baseline, announce it, then mark the visible findings accepted.
pub(super) fn update(
    args: &ParsedArgs,
    result: &mut AnalysisResult,
    stderr: &mut impl Write,
) -> Result<()> {
    if args.update_baseline {
        let path = args
            .baseline
            .as_ref()
            .expect("clap requires --baseline alongside --update-baseline");
        // A baseline written from a run that could not see the whole corpus records a partial
        // picture as "accepted", and everything the run missed is then silently accepted the first
        // time a complete run finds it. Refusing outright -- an operational error, not a warning
        // buried in a stream the caller may not read -- is the only outcome that cannot quietly
        // bake a coverage gap into a committed file.
        if result.incomplete() {
            anyhow::bail!(
                "refusing to write baseline {}: this analysis is incomplete, so it does not know \
                 what it would be accepting. Fix the reported diagnostics (or re-run without \
                 --update-baseline to see them) and try again.",
                path.display()
            );
        }
        let update = vitest_dedup::modes::write_baseline(path, &result.findings)?;
        writeln!(
            stderr,
            "vitest-dedup: wrote baseline {}: {} finding(s) recorded ({} added, {} removed).",
            crate::diagnostics::Sanitized::new(&path.display().to_string()),
            update.recorded,
            update.added,
            update.removed
        )?;
        vitest_dedup::modes::mark_all_baselined(result);
    }
    Ok(())
}
