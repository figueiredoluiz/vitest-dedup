//! The `vitest-dedup` command-line entry point.
//!
//! Orchestrates discovery, extraction, analysis and reporting, including CLI-specific path
//! handling, diagnostics, source retention and output writing. Library modules expose the
//! individual stages; this binary composes them and preserves their exit-code contract.

use anyhow::Result;
#[cfg(test)]
use std::path::Path;
use std::process::ExitCode as ProcessExitCode;
use vitest_dedup::analysis;
use vitest_dedup::cli::{ExitCode, ParsedArgs};
use vitest_dedup::config::Config;
use vitest_dedup::model::AnalysisResult;
use vitest_dedup::modes;

mod baseline_update;
mod diagnostics;
mod file_settings;
mod globals_diagnostic;
mod live_read;
mod pipeline;
mod report_output;
mod revision_baseline;
use diagnostics::Sanitized;

mod rss;
mod stdout;

#[cfg(test)]
mod memory_roof_tests;

mod read_pass;

/// Run the CLI, preserving quality-gate exit codes and reporting operational errors with
/// sanitized diagnostics.
fn main() -> ProcessExitCode {
    match run() {
        Ok(code) => process_code(code),
        Err(error) => {
            // Operational failures are distinguishable from quality-gate failures. Conflating them
            // would make CI unable to tell "your tests are duplicated" from "the analyzer broke".
            // The error chain can carry repository-controlled text (a path from a
            // `.with_context` wrapper, a config value quoted back in a validation message):
            // sanitized the same way a reporter would, so it cannot forge or rewrite this line.
            let _ = diagnostics::write_error(&mut std::io::stderr().lock(), &error);
            process_code(ExitCode::OperationalError)
        }
    }
}

/// Narrows the documented exit-code contract to the `u8` the process API accepts.
///
/// `ExitCode::code` returns `i32` to match the contract as documented; every variant is in `0..=2`,
/// so the conversion cannot lose information. Clamping rather than casting keeps that true even if
/// a future variant is added carelessly.
fn process_code(code: ExitCode) -> ProcessExitCode {
    ProcessExitCode::from(u8::try_from(code.code()).unwrap_or(2))
}

/// Selects zero-extraction advice from the recorded exclusions for the files read.
fn zero_extraction_advice(all_reads_refused: bool) -> &'static str {
    if all_reads_refused {
        "Every file read was refused. Check the per-file diagnostics and recorded analysis \
         exclusions for this run."
    } else {
        "The analyzer extracted no tests from the files that were read. Check whether the project \
         enables `test.globals = true` (or re-run with --globals), and whether a build-time \
         transform such as `unplugin-auto-import` injects Vitest APIs that are absent from the \
         source this static analyzer reads."
    }
}

/// Relativizes a diagnostic path, normalizes separators and sanitizes repository-controlled text.
/// All stderr path diagnostics use this helper so display rules remain consistent.
fn diagnostic_path(path: &std::path::Path, root: &std::path::Path) -> Sanitized {
    Sanitized::new(&display_relative(path, root))
}

/// A relativized path spelled with `/` on every platform, for anything a human or a gate reads.
///
/// `.display()` on its own renders the PLATFORM separator, so stderr said `src\broken.test.ts` on
/// Windows while every reporter in the same run said `src/broken.test.ts` — the reporters normalize
/// through `report_safe_path`, and `analysis.rs` normalizes its ordering key for the same reason its
/// doc gives: otherwise determinism becomes platform-dependent. stderr was the one surface left out,
/// which is why `stderr_diagnostic_paths_are_relativized_against_the_analysis_root` failed on
/// windows-latest and nowhere else.
///
/// Separators are normalized BEFORE sanitizing, the same order `report_safe_path` uses, so a
/// control character cannot hide a separator from the replacement.
fn display_relative(path: &std::path::Path, root: &std::path::Path) -> String {
    relativize_test_path(path, root)
        .to_string_lossy()
        .replace('\\', "/")
}

/// Makes a test path root-relative when possible. Existing paths get a canonical comparison
/// if lexical stripping fails, including equivalent Windows verbatim-prefix spellings.
/// Paths pass through unchanged only when lexical stripping and canonical comparison both fail.
fn relativize_test_path(path: &std::path::Path, root: &std::path::Path) -> std::path::PathBuf {
    if let Ok(relative) = path.strip_prefix(root) {
        return relative.to_path_buf();
    }

    let canonical_relative = path
        .canonicalize()
        .and_then(|path| root.canonicalize().map(|root| (path, root)))
        .ok()
        .and_then(|(path, root)| path.strip_prefix(root).map(ToOwned::to_owned).ok());

    canonical_relative.unwrap_or_else(|| path.to_path_buf())
}

/// Builds a report path from the `--output` prefix and a reporter's extension.
///
/// A prefix is a filename stem, not a directory: `--output reports/vitest-dedup` yields
/// `reports/vitest-dedup.json`. Treating it as a directory would silently change where a caller's
/// report lands when a second reporter is added later.
fn report_path(prefix: &std::path::Path, extension: &str) -> std::path::PathBuf {
    let mut path = prefix.to_path_buf();
    let stem = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "vitest-dedup".to_owned());
    path.set_file_name(format!("{stem}.{extension}"));
    path
}

/// Start an extraction pass with its live changed-file scope already charged.
fn memory_roof(args: &ParsedArgs, changed_path_bytes: usize) -> vitest_dedup::memory::MemoryRoof {
    let mut roof = vitest_dedup::memory::MemoryRoof::new(memory_budget_bytes(args));
    roof.charge(&[], changed_path_bytes);
    roof
}

/// The resolved byte limit shared by retained corpus and historical-index construction.
fn memory_budget_bytes(args: &ParsedArgs) -> Option<u64> {
    args.memory_budget_mib
        .map(|mib| mib.saturating_mul(1024 * 1024))
}

/// Compare all retained extraction data at a file boundary in either analysis pass.
fn extraction_exceeds_roof(
    roof: &vitest_dedup::memory::MemoryRoof,
    engine: &vitest_dedup::corpus::Engine,
    suppressions: &modes::InlineSuppressionIndex,
    resident: impl FnOnce() -> Option<u64>,
) -> bool {
    use vitest_dedup::memory::HeapBytes;
    roof.exceeded_with_heap(
        engine
            .heap_bytes()
            .saturating_add(suppressions.heap_bytes()),
        resident,
    )
}

/// Parse arguments and run discovery, extraction, analysis and reporting with native RSS samples.
fn run() -> Result<ExitCode> {
    run_with_rss(ParsedArgs::parse()?, rss::current_bytes)
}

/// Run the pipeline with an injectable current-RSS reader for deterministic boundary tests.
fn run_with_rss(args: ParsedArgs, resident: impl FnMut() -> Option<u64>) -> Result<ExitCode> {
    run_with_engine(args, resident, vitest_dedup::corpus::Engine::default())
}

/// [`run_with_rss`] with the engine given.
fn run_with_engine(
    args: ParsedArgs,
    mut resident: impl FnMut() -> Option<u64>,
    engine: vitest_dedup::corpus::Engine,
) -> Result<ExitCode> {
    // This unlocked type avoids blocking the extraction worker's stderr writes.
    let mut stderr: std::io::Stderr = std::io::stderr();
    let setup = pipeline::Setup::new(args)?;
    pipeline::Run {
        setup: &setup,
        engine,
        resident: &mut resident,
        stderr: &mut stderr,
    }
    .execute()
}

/// Determines the final process exit code for a completed run, applying `--fail-on-incomplete` on
/// top of the quality-gate decision.
///
/// An incomplete analysis under `--fail-on-incomplete` is an *operational* failure
/// ([`ExitCode::OperationalError`]), not a quality-gate failure: the corpus did not fail the
/// configured rules, the analyzer failed to fully read it. Returning
/// [`ExitCode::QualityGateFailed`] here (as an earlier version of this function did) made
/// incomplete coverage indistinguishable from a real duplicate-test finding, which is exactly the
/// distinction `cli.rs`'s [`ExitCode`] contract exists to preserve -- see its doc comment.
///
/// `--fail-on-new` is the opposite case and is deliberately [`ExitCode::QualityGateFailed`]: the
/// analyzer ran to completion and the corpus carries more duplication than the baseline accounts
/// for. That is a policy outcome, exactly like exceeding `--threshold`, and a CI pipeline routing
/// "the analyzer broke" and "you added duplicate tests" to the same place cannot act on either.
///
/// A run with zero executable tests has no quality result and is therefore operational code 2,
/// unless it still carries a real suite-level quality failure. `--fail-on-new` and
/// [`analysis::exit_code`] are consequently checked inside that branch before the empty run is
/// classified as operational. For a non-empty run, their relative order is immaterial because
/// both return [`ExitCode::QualityGateFailed`].
fn final_exit_code(
    fail_on_incomplete: Option<vitest_dedup::cli::FailOnIncomplete>,
    fail_on_new: Option<usize>,
    result: &AnalysisResult,
    config: &Config,
) -> ExitCode {
    // C10: the flag counts a class of causes, not every cause blindly. `None` is the flag
    // absent (off). `Reads` and `Limits` are the two responses a pipeline can automate --
    // fix the repository, or raise this tool's budgets -- and `Any` keeps the original
    // single-bool meaning, deliberate run-mode policies (changed-file withholding) included.
    if let Some(class) = fail_on_incomplete {
        let incomplete_for_this_flag = match class {
            vitest_dedup::cli::FailOnIncomplete::Any => result.incomplete(),
            vitest_dedup::cli::FailOnIncomplete::Reads => result.incomplete_causes.failed_reads(),
            vitest_dedup::cli::FailOnIncomplete::Limits => result.incomplete_causes.hit_limits(),
        };
        if incomplete_for_this_flag {
            return ExitCode::OperationalError;
        }
    }
    // A run that measured no executable tests ordinarily has no quality result to report. Suite
    // containers are the exception: `duplicate-suite` can legitimately report them while this
    // count remains zero. Preserve a real quality failure (including `--fail-on-new`) before
    // classifying a finding-free/Warning-only empty measurement as operational; the ordering for
    // every non-empty run remains unchanged below.
    if result.tests_analyzed == 0 {
        if fail_on_new.is_some_and(|limit| result.modes.new_findings > limit) {
            return ExitCode::QualityGateFailed;
        }
        let quality_exit = analysis::exit_code(result, config);
        if quality_exit != ExitCode::Success {
            return quality_exit;
        }
        return ExitCode::OperationalError;
    }
    if fail_on_new.is_some_and(|limit| result.modes.new_findings > limit) {
        return ExitCode::QualityGateFailed;
    }
    analysis::exit_code(result, config)
}

/// Color requires an eligible TTY and working ANSI support; opt-outs avoid console mutation.
fn terminal_color_enabled(
    is_terminal: bool,
    no_color: Option<&std::ffi::OsStr>,
    enable_ansi: impl FnOnce() -> bool,
) -> bool {
    is_terminal && !no_color.is_some_and(|value| !value.is_empty()) && enable_ansi()
}

/// Enables VT on Windows stdout only, falling back to plain text on any console error.
fn enable_stdout_ansi() -> bool {
    #[cfg(windows)]
    {
        winapi_util::console::Console::stdout()
            .and_then(|mut console| console.set_virtual_terminal_processing(true))
            .is_ok()
    }
    #[cfg(not(windows))]
    {
        true
    }
}

#[cfg(test)]
#[path = "tests/cli/mod.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/cli/output_quality.rs"]
mod output_quality;
