//! Bookkeeping shared by current and committed CLI extraction passes.

use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use vitest_dedup::modes::InlineSuppressionIndex;

/// Recorded file populations at the boundary between extraction and analysis.
pub(super) struct ExtractionSummary {
    discovered: usize,
    read: usize,
    refused: usize,
}

impl ExtractionSummary {
    /// Retains the counters already established by discovery and the extraction pass.
    pub(super) fn new(discovered: usize, read: usize, refused: usize) -> Self {
        Self {
            discovered,
            read,
            refused,
        }
    }

    /// Explains an empty measurement and returns whether it must set `nothing_read`.
    pub(super) fn write_empty_diagnostic(
        &self,
        stderr: &mut impl Write,
        engine: &vitest_dedup::corpus::Engine,
        root: &Path,
    ) -> Result<bool> {
        if self.discovered == 0 {
            writeln!(
                stderr,
                "\nvitest-dedup: discovered no test file(s) under the analysis root.\n\
                 This is not a clean result -- nothing was analyzed. The usual causes are an \
                 `include` glob that matches no files, or a root that holds no tests."
            )?;
        } else if engine.tests == 0 {
            if self.read > 0 {
                // Only an explanation covering every read file can replace ordinary advice.
                self.write_read_empty(stderr, engine, root)?;
            } else {
                writeln!(
                    stderr,
                    "\nvitest-dedup: discovered {} test file(s) but could not read any of them.\n\
                     This is not a clean result -- nothing was analyzed. See the diagnostic(s) below \
                     for why each file could not be read.",
                    self.discovered
                )?;
            }
        } else {
            return Ok(false);
        }
        Ok(true)
    }

    /// Explain readable files using only recorded empty-table, container and refusal facts.
    fn write_read_empty(
        &self,
        stderr: &mut impl Write,
        engine: &vitest_dedup::corpus::Engine,
        root: &Path,
    ) -> Result<()> {
        let proven_empty_files: BTreeSet<PathBuf> = engine
            .proven_empty_files()
            .iter()
            .map(|relative| root.join(relative))
            .collect();
        if proven_empty_files.len() == self.read {
            writeln!(
                stderr,
                "\nvitest-dedup: discovered {} test file(s) but extracted no tests.\n\
                 This is not a clean result -- nothing was analyzed. But this is not the \
                 usual `test.globals` failure: every declaration found is a statically \
                 empty `.each`/`.for` table (`test.each([])`, `describe.each([])`, ...), \
                 which Vitest itself runs zero times -- it reports \"No test suite found in \
                 file\" for exactly this shape, not a clean pass. Affected file(s):",
                self.discovered,
            )?;
            crate::diagnostics::write_empty_files(stderr, &proven_empty_files, root)?;
        } else if engine.containers > 0 {
            writeln!(
                stderr,
                "\nvitest-dedup: discovered {} test file(s) but extracted only suite \
                 containers and no executable tests.\n\
                 This is not a clean result -- nothing was analyzed. Add an executable \
                 `test`/`it`/`bench` declaration, or check why the suite's expected children \
                 were not present in the source this static analyzer reads.",
                self.discovered
            )?;
        } else {
            writeln!(
                stderr,
                "\nvitest-dedup: discovered {} test file(s) but extracted no tests.\n\
                 This is not a clean result -- nothing was analyzed. {}",
                self.discovered,
                crate::zero_extraction_advice(self.refused == self.read),
            )?;
        }
        Ok(())
    }
}

/// File counts recorded at a pass's memory-roof boundary.
pub(super) struct ReadProgress {
    files_read: usize,
    remaining: usize,
}

impl ReadProgress {
    /// Records read and remaining files without changing the pass's admission decision.
    pub(super) fn new(files_read: usize, remaining: usize) -> Self {
        Self {
            files_read,
            remaining,
        }
    }

    /// Writes memory-stop advice to the caller's sink, propagating output errors.
    pub(super) fn write_roof_diagnostic(
        &self,
        stderr: &mut impl Write,
        pass: &str,
        budget_mib: Option<u64>,
    ) -> Result<()> {
        let Self {
            files_read,
            remaining,
        } = self;
        writeln!(
            stderr,
            "\nvitest-dedup: the {pass} reached the memory budget ({} MiB) after {files_read} file(s); \
             {remaining} remaining file(s) were not analyzed. Raise --max-memory, pass \
             --no-memory-cap, or narrow the analyzed directory or `include`.",
            budget_mib.unwrap_or_default()
        )?;
        Ok(())
    }
}

/// Helper identities seen in one extraction pass, bound to that pass's analysis root.
pub(super) struct HelperSources<'a> {
    root: &'a Path,
    seen: BTreeSet<PathBuf>,
}

impl<'a> HelperSources<'a> {
    /// Starts an independent helper set for a current or committed pass.
    pub(super) fn new(root: &'a Path) -> Self {
        Self {
            root,
            seen: BTreeSet::new(),
        }
    }

    /// Scans engine-used helpers once and optionally retains their text for HTML output.
    pub(super) fn take(
        &mut self,
        sources: impl IntoIterator<Item = (PathBuf, String)>,
        suppressions: &mut InlineSuppressionIndex,
        mut retain: Option<(&mut BTreeMap<PathBuf, String>, &mut usize)>,
    ) {
        for (path, source) in sources {
            if !self.seen.insert(path.clone()) {
                continue;
            }
            // The engine names its helpers root-relative already; resolving one against the
            // working directory would join it to a different file of the same relative name.
            let relative = if path.is_absolute() {
                crate::relativize_test_path(&path, self.root)
            } else {
                path.clone()
            };
            suppressions.scan(&source, &relative);
            if let Some((kept, text)) = retain.as_mut() {
                let length = source.len();
                if kept.insert(relative, source).is_none() {
                    **text += length;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ExtractionSummary, HelperSources, ReadProgress};
    use std::collections::BTreeMap;
    use std::io::{self, Write};
    use std::path::{Path, PathBuf};
    use vitest_dedup::memory::HeapBytes;
    use vitest_dedup::modes::InlineSuppressionIndex;

    /// Both pass names preserve their independent counts and optional budget display.
    #[test]
    fn memory_stop_advice_preserves_pass_budget_and_counts() {
        for pass in ["analysis", "base revision"] {
            for budget in [None, Some(0), Some(32)] {
                for (read, remaining) in [(0, 0), (2, 7), (9, 1)] {
                    let mut output = Vec::new();
                    ReadProgress::new(read, remaining)
                        .write_roof_diagnostic(&mut output, pass, budget)
                        .unwrap();
                    assert_eq!(String::from_utf8(output).unwrap(), format!(
                        "\nvitest-dedup: the {pass} reached the memory budget ({} MiB) after {read} file(s); \
                         {remaining} remaining file(s) were not analyzed. Raise --max-memory, pass \
                         --no-memory-cap, or narrow the analyzed directory or `include`.\n",
                        budget.unwrap_or(0)
                    ));
                }
            }
        }
    }

    struct BrokenWriter;

    impl Write for BrokenWriter {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::Error::new(io::ErrorKind::BrokenPipe, "closed sink"))
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// A closed diagnostic sink remains an output error rather than a successful report.
    #[test]
    fn memory_stop_advice_propagates_writer_errors() {
        let error = ReadProgress::new(1, 2)
            .write_roof_diagnostic(&mut BrokenWriter, "analysis", Some(8))
            .unwrap_err();
        assert_eq!(
            error.downcast_ref::<io::Error>().unwrap().kind(),
            io::ErrorKind::BrokenPipe
        );
    }

    /// A discovered but unread population names I/O failure, and a closed sink remains an error.
    #[test]
    fn unread_population_is_not_globals_advice_and_propagates_sink_errors() {
        let engine = vitest_dedup::corpus::Engine::default();
        let summary = ExtractionSummary::new(2, 0, 0);
        let mut output = Vec::new();
        assert!(summary
            .write_empty_diagnostic(&mut output, &engine, Path::new("root"))
            .unwrap());
        let text = String::from_utf8(output).unwrap();
        assert!(text.contains("discovered 2 test file(s) but could not read any of them"));
        assert!(text.contains("See the diagnostic(s) below"));
        assert!(!text.contains("globals"));
        let error = summary
            .write_empty_diagnostic(&mut BrokenWriter, &engine, Path::new("root"))
            .unwrap_err();
        assert_eq!(
            error.downcast_ref::<io::Error>().unwrap().kind(),
            io::ErrorKind::BrokenPipe
        );
    }

    /// Separate helper batches keep the first text and charge new UTF-8 payloads once.
    #[test]
    fn helper_batches_preserve_first_text_and_retained_bytes() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("absolute.ts");
        let source = "// é\n";
        let mut seen = HelperSources::new(root.path());
        let mut index = InlineSuppressionIndex::default();
        let mut kept = BTreeMap::from([(PathBuf::from("existing.ts"), "old".to_owned())]);
        let mut text = 3;
        seen.take(
            [(path.clone(), source.to_owned())],
            &mut index,
            Some((&mut kept, &mut text)),
        );
        seen.take(
            [
                (path, "replacement".to_owned()),
                (PathBuf::from("relative.ts"), source.to_owned()),
            ],
            &mut index,
            Some((&mut kept, &mut text)),
        );
        assert_eq!(kept.len(), 3);
        assert_eq!(kept[Path::new("absolute.ts")], source);
        assert_eq!(kept[Path::new("relative.ts")], source);
        assert_eq!(kept[Path::new("existing.ts")], "old");
        assert_eq!(text, 3 + source.len() * 2);
    }

    /// Unretained helpers still supply directives; a new pass gets its own seen set.
    #[test]
    fn unretained_helpers_keep_directives_and_passes_do_not_share_seen_keys() {
        let root = tempfile::tempdir().unwrap();
        let source = "// vitest-dedup-disable-next-line shared\ncase\n";
        let entry = (PathBuf::from("helper.ts"), source.to_owned());
        let mut seen = HelperSources::new(root.path());
        let mut index = InlineSuppressionIndex::default();
        let mut kept = BTreeMap::new();
        let mut text = 0;
        seen.take(std::iter::empty(), &mut index, None);
        assert_eq!(index.heap_bytes(), 0);
        seen.take([entry.clone()], &mut index, None);
        let scanned = index.heap_bytes();
        assert!(scanned > 0);
        seen.take([entry.clone()], &mut index, Some((&mut kept, &mut text)));
        assert!(kept.is_empty());
        assert_eq!(text, 0);
        assert_eq!(index.heap_bytes(), scanned);
        HelperSources::new(root.path()).take([entry], &mut index, Some((&mut kept, &mut text)));
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[Path::new("helper.ts")], source);
        assert_eq!(text, source.len());
    }
}
