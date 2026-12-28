//! Bounded direct-case and diagnostic reads for one invocation.

use super::*;
use crate::corpus::{file_read, FileCorpus};

pub(super) struct DirectCases {
    pub cases: HashMap<u32, Vec<TestCase>>,
    pub diagnostics: Vec<(PathBuf, crate::corpus::records::DiagnosticHook)>,
}

impl Planner<'_> {
    /// Charge inventory copies and retain direct cases by site with their invocation origin.
    pub(super) fn read_direct_cases(
        &mut self,
        location: &Location<'_>,
        frame: &Frame,
        run: &mut Run,
    ) -> Option<DirectCases> {
        let mut direct: HashMap<u32, Vec<TestCase>> = HashMap::new();
        let mut diagnostic_hooks = Vec::new();
        if !frame.sites.is_empty() {
            self.frame_facts_copy_work(frame)?;
            // read_parsed privately copies the inventory and selected modifiers once more.
            self.frame_facts_copy_work(frame)?;
            let corpus = self.read_invocation(location, frame.clone(), run)?;
            diagnostic_hooks.extend(corpus.diagnostic_hooks.clone());
            for mut case in corpus.tests {
                case.origin = Some(Origin {
                    path: location.relative.to_path_buf(),
                    registration_files: vec![self.owner.clone()],
                    call: self.invocation.clone(),
                });
                direct.entry(case.span.start_byte).or_default().push(case);
            }
        }
        Some(DirectCases {
            cases: direct,
            diagnostics: diagnostic_hooks,
        })
    }

    /// Read hook diagnostics with a separate table allowance when diagnostics are enabled.
    pub(super) fn read_hook_diagnostics(
        &mut self,
        location: &Location<'_>,
        frame: &Frame,
        run: &mut Run,
    ) -> Option<Vec<(PathBuf, crate::corpus::records::DiagnosticHook)>> {
        if run.diagnostics && !location.hooks.is_empty() {
            self.frame_facts_copy_work(frame)?;
            self.frame_facts_copy_work(frame)?;
            let mut diagnostic_frame = frame.clone();
            diagnostic_frame.diagnostic_only = true;
            diagnostic_frame
                .sites
                .extend(location.hooks.iter().copied());
            // This second read supplies hook diagnostics. Its table expansions have their
            // own file-wide allowance so enabling diagnostics preserves the semantic result.
            std::mem::swap(&mut run.tables, &mut run.diagnostic_tables);
            let diagnostics = self.read_invocation(location, diagnostic_frame, run);
            std::mem::swap(&mut run.tables, &mut run.diagnostic_tables);
            return Some(diagnostics?.diagnostic_hooks);
        }
        Some(Vec::new())
    }

    /// Index only the snapshot checked by frame preparation, retaining it if it fits.
    fn read_invocation(
        &mut self,
        location: &Location<'_>,
        frame: Frame,
        run: &mut Run,
    ) -> Option<FileCorpus> {
        let source = self.sources.get_mut(location.relative)?;
        let transient;
        let lines: &Lines = match &mut source.lines {
            Some(lines) => lines,
            empty @ None => {
                transient = file_read::index_source(&source.text);
                if let Some(remaining) = self
                    .remaining_line_index_bytes
                    .checked_sub(transient.heap_bytes())
                {
                    self.remaining_line_index_bytes = remaining;
                    empty.insert(transient)
                } else {
                    &transient
                }
            }
        };
        file_read::read_with_lines(location.module, self.setting, run, Some(frame), Some(lines))
            .ok()
    }
}
