//! Delivery of prepared CLI reports through the existing serializers.
use anyhow::{Context, Result};
use std::collections::BTreeMap;
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use vitest_dedup::cli::{ParsedArgs, ReporterKind};
use vitest_dedup::model::AnalysisResult;
use vitest_dedup::reporters::{
    HtmlReporter, JsonReporter, JsonlReporter, Reporter, SarifReporter, TerminalReportContext,
    TerminalReporter,
};

/// Borrowed inputs already prepared by the pipeline before report delivery.
pub(super) struct ReportOutput<'a> {
    pub(super) args: &'a ParsedArgs,
    pub(super) prefix: &'a Path,
    pub(super) result: &'a AnalysisResult,
    pub(super) terminal_context: &'a TerminalReportContext<'a>,
    pub(super) jsonl_reporter: &'a JsonlReporter,
    pub(super) retained_sources: &'a mut BTreeMap<PathBuf, String>,
}

impl ReportOutput<'_> {
    /// Deliver reports in requested order and flush the caller-owned stdout lock.
    pub(super) fn write(
        mut self,
        stdout: &mut crate::stdout::PipeWriter<std::io::StdoutLock<'_>>,
    ) -> Result<()> {
        let args = self.args;
        let result = self.result;
        let terminal_context = self.terminal_context;
        let jsonl_reporter = self.jsonl_reporter;
        let mut written = Vec::new();
        for reporter in &args.reporters {
            match reporter {
                ReporterKind::Terminal => {
                    let color = crate::terminal_color_enabled(
                        stdout.inner().is_terminal(),
                        std::env::var_os("NO_COLOR").as_deref(),
                        crate::enable_stdout_ansi,
                    );
                    TerminalReporter { no_color: !color }.write_report_with_context(
                        result,
                        terminal_context,
                        stdout,
                    )?;
                }
                ReporterKind::Jsonl => jsonl_reporter.write_report(result, stdout)?,
                ReporterKind::Json | ReporterKind::Html | ReporterKind::Sarif => {
                    written.push(self.write_file(reporter)?);
                }
            }
        }

        self.announce(stdout, &written)?;
        stdout.flush()?;
        Ok(())
    }

    /// Announce file-only output without contaminating a requested stdout report.
    fn announce(&self, stdout: &mut impl Write, written: &[PathBuf]) -> Result<()> {
        if !written.is_empty() && !self.args.reporters.iter().any(|r| r.writes_to_stdout()) {
            crate::diagnostics::write_reports_written(stdout, written)?;
        }
        Ok(())
    }

    /// Atomically publish one prepared file report, retaining its existing error context.
    fn write_file(&mut self, reporter: &ReporterKind) -> Result<PathBuf> {
        let extension = reporter
            .extension()
            .expect("file reporters declare an extension");
        let path = crate::report_path(self.prefix, extension);
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("creating report directory {}", parent.display()))?;
        }
        vitest_dedup::atomic_write::write(&path, |file| match reporter {
            ReporterKind::Json => JsonReporter::new().write_report(self.result, file),
            ReporterKind::Html => HtmlReporter::with_sources(std::mem::take(self.retained_sources))
                .write_report(self.result, file),
            ReporterKind::Sarif => SarifReporter::new().write_report(self.result, file),
            _ => unreachable!("only file reporters reach this arm"),
        })
        .with_context(|| format!("writing report {}", path.display()))?;
        Ok(path)
    }
}
