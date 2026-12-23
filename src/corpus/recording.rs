//! Admission diagnostics and owned storage for completed corpus reads.

use super::{
    exclusions, file, BlindFile, Engine, ExcludedFile, Exclusion, ExclusionReason, Failure,
    FileCorpus, ImportLimit, Refusal, Run, Setting, SiteRecord,
};
use crate::memory::HeapBytes;
use std::path::Path;

pub(super) struct ReadAttempt {
    pub(super) read: Result<Result<FileCorpus, Refusal>, Failure>,
    pub(super) confined: bool,
}

/// Extract on a parser-sized stack and return confinement status from the worker.
pub(super) fn read_on_worker(
    path: &Path,
    source: &str,
    setting: Setting<'_>,
    run: &mut Run,
) -> ReadAttempt {
    // On a stack sized for the parser: [`crate::lang::limits`].
    let confined = std::sync::atomic::AtomicBool::new(false);
    let confined_flag = &confined;
    let read = std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name("vitest-dedup-corpus".to_owned())
            .stack_size(crate::lang::limits::EXTRACTION_STACK_BYTES)
            .spawn_scoped(scope, move || {
                // A tsconfig-confined resolution leaves the root through the project's own
                // configuration; the read is partial.
                let corpus = file(path, source, setting, run);
                confined_flag.store(
                    crate::lang::take_confinement_refusal(),
                    std::sync::atomic::Ordering::Relaxed,
                );
                corpus
            })
            .map_err(|error| Failure::Start(error.to_string()))?
            .join()
            .map_err(|_| Failure::Panicked)
    });
    let confined = confined.load(std::sync::atomic::Ordering::Relaxed);
    ReadAttempt { read, confined }
}

struct RefusalContext<'a> {
    further: &'a [(ExclusionReason, String)],
    limit: Option<String>,
}

struct ReadDiagnostics {
    reasons: Vec<(ExclusionReason, String)>,
    context_partial: bool,
    counts: ExclusionCounts,
}

struct ExclusionCounts {
    unresolved: usize,
    nothing_to_compare: usize,
}

pub(super) struct RecordRead<'a> {
    pub(super) relative: &'a Path,
    pub(super) read: Result<Result<FileCorpus, Refusal>, Failure>,
    pub(super) keep_sites: bool,
    pub(super) further: Vec<(ExclusionReason, String)>,
    pub(super) confined: bool,
    pub(super) limit: Option<String>,
}

impl Engine {
    /// Adds what reading the file at `relative` gave, or why it did not run, with the shell's
    /// `further` reasons: its exclusion entry, if it has one, and whether it was read only in
    /// part.
    pub(super) fn record(&mut self, input: RecordRead<'_>) -> (Option<ExcludedFile>, bool) {
        let RecordRead {
            relative,
            read,
            keep_sites,
            further,
            confined,
            limit,
        } = input;
        let mut corpus = match self.read_result(
            relative,
            read,
            RefusalContext {
                further: &further,
                limit,
            },
        ) {
            Ok(corpus) => corpus,
            Err(entry) => return (entry, true),
        };
        self.empty_tables += corpus.empty_tables;
        self.containers += corpus.containers;
        let ReadDiagnostics {
            mut reasons,
            context_partial,
            counts,
        } = self.diagnose(&corpus);
        self.record_proven_empty(relative, &corpus, reasons.is_empty());
        reasons.extend(further);
        append_read_reasons(&mut reasons, &corpus, confined);
        let case_count = corpus.tests.len();
        let parse_errors = corpus.parse_errors;
        self.retain_cases(relative, &mut corpus);
        self.retain_population(relative, case_count, &counts);
        if keep_sites {
            self.retain_sites(relative, corpus.sites);
        }
        let entry = exclusions::counted_file(
            relative.to_path_buf(),
            reasons,
            counts.unresolved,
            case_count,
        );
        (entry, parse_errors > 0 || context_partial)
    }

    /// Turn a refusal into a zero-case exclusion, clearing cached state if extraction panicked.
    fn read_result(
        &mut self,
        relative: &Path,
        read: Result<Result<FileCorpus, Refusal>, Failure>,
        refusal_context: RefusalContext<'_>,
    ) -> Result<FileCorpus, Option<ExcludedFile>> {
        let RefusalContext { further, limit } = refusal_context;
        let unparsed = |reason, detail: String| {
            let mut reasons = vec![(reason, detail)];
            reasons.extend(further.iter().cloned());
            exclusions::counted_file(relative.to_path_buf(), reasons, 0, 0)
        };
        match read {
            Ok(Ok(corpus)) => Ok(corpus),
            Ok(Err(refusal)) => {
                Err(match refusal {
                    Refusal::UnsupportedSource => unparsed(
                        ExclusionReason::UnsupportedSource,
                        "the file's extension is not a JavaScript or TypeScript source type"
                            .to_owned(),
                    ),
                    Refusal::Fatal => unparsed(
                        ExclusionReason::ParseError,
                        "the file could not be parsed".to_owned(),
                    ),
                    // The parser refuses only what `parse_refusal` names, so the text is there.
                    Refusal::SourceLimit => {
                        unparsed(ExclusionReason::SourceLimit, limit.unwrap_or_default())
                    }
                })
            }
            // Nothing ran, so the caches are as the previous file left them.
            Err(Failure::Start(error)) => Err(unparsed(
                ExclusionReason::ExtractionFailed,
                format!("could not start the bounded analysis thread: {error}"),
            )),
            Err(Failure::Panicked) => {
                // A panic may have left the caches half-written. Keys do not depend on what was
                // read before, so the files after this one key the same from empty caches.
                self.run.clear();
                Err(unparsed(
                    ExclusionReason::ExtractionFailed,
                    "the file could not be read: the analysis failed and was recovered".to_owned(),
                ))
            }
        }
    }

    /// Keep prerequisite and parse reasons ahead of per-case exclusions in the report.
    fn diagnose(&mut self, corpus: &FileCorpus) -> ReadDiagnostics {
        if corpus
            .tests
            .iter()
            .any(|case| case.table_instances.is_some())
        {
            self.table_expansion_exhausted = true;
        }
        let (mut reasons, context_partial) = self.context_reasons(corpus);
        if corpus.parse_errors > 0 {
            reasons.push((
                ExclusionReason::ParseError,
                "the parser reported errors; the file was read as far as it parsed".to_owned(),
            ));
        }
        let mut unresolved = 0;
        let mut nothing_to_compare = 0;
        for (exclusion, count) in corpus.exclusions() {
            if let Some((reason, detail)) = exclusion.reason() {
                unresolved += count;
                reasons.push((reason, detail.to_owned()));
            } else {
                nothing_to_compare += count;
            }
        }
        ReadDiagnostics {
            reasons,
            context_partial,
            counts: ExclusionCounts {
                unresolved,
                nothing_to_compare,
            },
        }
    }

    /// Move extracted records into engine storage and charge their retained heap size.
    fn retain_cases(&mut self, relative: &Path, corpus: &mut FileCorpus) {
        use crate::memory::HeapBytes;
        self.eligible = corpus
            .tests
            .iter()
            .filter(|case| case.gate_eligible())
            .map(|case| {
                case.table_instances
                    .unwrap_or(1)
                    .saturating_mul(case.iterations as usize)
            })
            .fold(self.eligible, usize::saturating_add);
        let cases = (relative.to_path_buf(), std::mem::take(&mut corpus.tests));
        self.retained.cases = self.retained.cases.saturating_add(cases.heap_bytes());
        self.files.push(cases);
        let suites = (relative.to_path_buf(), std::mem::take(&mut corpus.suites));
        self.retained.suites = self.retained.suites.saturating_add(suites.heap_bytes());
        self.suites.push(suites);
        let hooks = (relative.to_path_buf(), std::mem::take(&mut corpus.hooks));
        self.retained.hooks = self.retained.hooks.saturating_add(hooks.heap_bytes());
        self.hooks.push(hooks);
        for hook in std::mem::take(&mut corpus.diagnostic_hooks) {
            self.retained.hooks = self.retained.hooks.saturating_add(hook.heap_bytes());
            self.diagnostic_hooks.push(hook);
        }
    }

    /// Record a file whose only registrations were proved empty tables.
    fn record_proven_empty(&mut self, relative: &Path, corpus: &FileCorpus, reasons_empty: bool) {
        // A file's own refusals, before the shell's reasons (an undetermined `globals` is no part of
        // why a file has nothing to compare).
        if corpus.tests.is_empty()
            && corpus.containers == 0
            && reasons_empty
            && corpus.empty_tables > 0
        {
            let path = relative.to_path_buf();
            self.retained.blind = self.retained.blind.saturating_add(path.heap_bytes());
            self.proven_empty.push(path);
        }
    }

    /// Preserve import limit details and report table exhaustion independently of partial reads.
    fn context_reasons(&mut self, corpus: &FileCorpus) -> (Vec<(ExclusionReason, String)>, bool) {
        let mut reasons: Vec<(ExclusionReason, String)> = Vec::new();
        let mut context_partial = false;
        for refusal in &corpus.context_refusals {
            if *refusal == Exclusion::TableCaseLimit {
                self.table_expansion_exhausted = true;
            } else {
                context_partial = true;
            }
            if let Some((reason, detail)) = refusal.reason() {
                let detail = if *refusal == Exclusion::ImportLimit {
                    corpus
                        .import_limit
                        .as_ref()
                        .map_or_else(|| detail.to_owned(), ImportLimit::detail)
                } else {
                    detail.to_owned()
                };
                reasons.push((reason, detail));
            }
        }
        (reasons, context_partial)
    }

    /// Aggregate case counts and record files with unresolved cases and no comparable cases.
    fn retain_population(&mut self, relative: &Path, case_count: usize, counts: &ExclusionCounts) {
        self.tests += case_count;
        self.unresolved += counts.unresolved;
        if counts.unresolved > 0 && counts.unresolved + counts.nothing_to_compare == case_count {
            let blind = BlindFile {
                path: relative.to_path_buf(),
                tests: counts.unresolved,
            };
            self.retained.blind = self.retained.blind.saturating_add(blind.heap_bytes());
            self.blind.push(blind);
        }
    }

    /// Pair diagnostic sites with their file and account for the retained records.
    fn retain_sites(&mut self, relative: &Path, sites: Vec<SiteRecord>) {
        for site in sites {
            let site = (relative.to_path_buf(), site);
            self.retained.sites = self.retained.sites.saturating_add(site.heap_bytes());
            self.sites.push(site);
        }
    }
}

/// Report confinement and incomplete traces without changing the unresolved-case count.
fn append_read_reasons(
    reasons: &mut Vec<(ExclusionReason, String)>,
    corpus: &FileCorpus,
    confined: bool,
) {
    // Named so a comparable file read under a configuration that reaches past the root is
    // visible, not an unattributed partial count.
    if confined {
        reasons.push((
            ExclusionReason::ImportOutsideRoot,
            "an import resolved outside the analysis root through the tsconfig and was not read"
                .to_owned(),
        ));
    }
    // Last, so it never outranks a cause that excludes a test, and not counted: only the rules
    // that read a trace leave the case out.
    if corpus
        .tests
        .iter()
        .any(|test| test.exclusion.is_none() && !test.trace_complete)
    {
        reasons.push((
            ExclusionReason::IncompleteTrace,
            "a test's behavior was not read to the end, so near-duplicate-test, subsumed-test and \
             parameterization-candidate do not compare it"
                .to_owned(),
        ));
    }
}
