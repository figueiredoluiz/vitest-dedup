//! Report preparation and delivery at the completed-analysis boundary.
use super::*;
use vitest_dedup::reporters::{JsonlReporter, TerminalReportContext};

impl<R: FnMut() -> Option<u64>> Run<'_, R> {
    /// Prepare reporters at the original peak-RSS boundary, holding stdout through diagnostics.
    pub(super) fn write(
        self,
        mut read: ReadState,
        mut analyzed: Analyzed,
        timing: Option<DetectionTiming>,
    ) -> Result<ExitCode> {
        let args = &self.setup.args;
        crate::baseline_update::update(args, &mut analyzed.result, self.stderr)?;
        let prefix = args
            .output
            .clone()
            .unwrap_or_else(|| PathBuf::from("reports/vitest-dedup"));
        let jsonl = analyzed.jsonl(args, &read, self.engine);
        let exit = crate::final_exit_code(
            args.fail_on_incomplete,
            args.fail_on_new,
            &analyzed.result,
            &self.setup.config,
        );
        let terminal = TerminalReportContext::new(&self.setup.config, exit).with_timing(timing);
        let mut stdout = crate::stdout::PipeWriter::new(std::io::stdout().lock());
        crate::report_output::ReportOutput {
            args,
            prefix: &prefix,
            result: &analyzed.result,
            terminal_context: &terminal,
            jsonl_reporter: &jsonl,
            retained_sources: &mut read.retained_sources,
        }
        .write(&mut stdout)?;
        analyzed.write_diagnostics(&read, self.setup, self.stderr)?;
        Ok(exit)
    }
}

impl Analyzed {
    /// Stamp peak RSS after prefix allocation, transferring fingerprints only when requested.
    fn jsonl(&mut self, args: &ParsedArgs, read: &ReadState, mut engine: Engine) -> JsonlReporter {
        let peak = args.debug_memory.then(crate::rss::peak_bytes).flatten();
        let memory = self.memory.take().map(|report| report.with_peak_rss(peak));
        JsonlReporter::new()
            .with_run_memory(
                memory,
                vitest_dedup::memory::HeapBytes::heap_bytes(&read.inline_suppressions),
            )
            .with_owned(
                if args.emit_test_fingerprints {
                    std::mem::take(&mut self.files)
                } else {
                    Vec::new()
                },
                engine.take_diagnostic_hooks(),
            )
            .with_sites(engine.into_sites())
    }
}
