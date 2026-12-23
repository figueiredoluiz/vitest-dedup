//! Shell-facing corpus read operations and diagnostics.

use super::{
    lang, recording, BlindFile, Engine, ExcludedFile, ExclusionReason, FileRead, Path, PathBuf,
    RecordRead, Refusal, Run, Setting,
};

impl Engine {
    /// Skipped row proofs remain read uncertainty as well as table allowance exhaustion.
    pub fn record_read_causes(&self, causes: &mut crate::model::IncompleteCauses) {
        causes.unresolved_contexts = self.unresolved;
        causes.table_expansion_exhausted = self.table_expansion_exhausted;
    }

    /// An engine whose imports and resolver metadata come from one explicit source view.
    pub fn with_sources(sources: lang::Sources) -> Self {
        Self {
            run: Run::with_sources(sources),
            ..Self::default()
        }
    }

    /// Reads one test file at `path` (`relative` to the root): its exclusion entry, if it has one,
    /// and whether the file was read only in part. `further` holds reasons the shell found before
    /// the read (an undetermined `globals`), listed after the engine's own.
    pub fn read(
        &mut self,
        path: &Path,
        relative: &Path,
        source: &str,
        setting: Setting,
        keep_sites: bool,
        further: Vec<(ExclusionReason, String)>,
    ) -> (Option<ExcludedFile>, bool) {
        let read = self.read_with_sources(path, relative, source, setting, keep_sites, further);
        (read.excluded_file, read.partial)
    }

    /// Read with exact helper snapshots for source directives and source-aware reporters.
    /// Snapshots remain transient unless the shell explicitly retains them for a report.
    pub fn read_with_sources(
        &mut self,
        path: &Path,
        relative: &Path,
        source: &str,
        setting: Setting,
        keep_sites: bool,
        further: Vec<(ExclusionReason, String)>,
    ) -> FileRead {
        self.read_with_admission(path, relative, source, setting, keep_sites, further)
            .0
    }

    /// Read helper snapshots and report whether extraction admitted the source, including a partial read.
    pub fn read_with_admission(
        &mut self,
        path: &Path,
        relative: &Path,
        source: &str,
        setting: Setting,
        keep_sites: bool,
        further: Vec<(ExclusionReason, String)>,
    ) -> (FileRead, bool) {
        self.run.diagnostics = keep_sites;
        let recording::ReadAttempt { mut read, confined } =
            recording::read_on_worker(path, source, setting, &mut self.run);
        let source_admitted = matches!(&read, Ok(Ok(_)));
        let helper_sources = match &mut read {
            Ok(Ok(corpus)) => std::mem::take(&mut corpus.helper_sources),
            _ => Vec::new(),
        };
        // A budget refusal is named by the bound it hit.
        let limit = matches!(read, Ok(Err(Refusal::SourceLimit)))
            .then(|| crate::lang::limits::parse_refusal(source))
            .flatten();
        let (excluded_file, partial) = self.record(RecordRead {
            relative,
            read,
            keep_sites,
            further,
            confined,
            limit,
        });
        let partial = partial || confined;
        (
            FileRead {
                excluded_file,
                partial,
                helper_sources,
            },
            source_admitted,
        )
    }

    /// Files, by path relative to the root, whose only declarations are statically empty tables.
    pub fn proven_empty_files(&self) -> &[PathBuf] {
        &self.proven_empty
    }

    /// Blind files, ordered by decreasing unresolved count and then by path.
    pub fn blind_files(&self) -> Vec<BlindFile> {
        let mut blind = self.blind.clone();
        blind.sort_by(|a, b| a.rank().cmp(&b.rank()));
        blind
    }
}
