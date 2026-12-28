//! Bound project-import traversal and reuse only recorded owned proofs.

mod traversal;

use super::{
    module, Input, ModuleExports, Modules, ParsedImport, ProjectImports, RefusedExports, Setting,
    SourceLimitEdge, MAX_DEPTH, MAX_IMPORT_ANALYSES, MAX_IMPORT_RETAINED_BYTES, UNREAD_IMPORTS,
};
use crate::lang::Parsed;
use crate::memory::HeapBytes;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// The unresolved project import and its existing analysis context.
pub(super) struct ProjectImport<'a> {
    from: &'a Path,
    specifier: &'a str,
    setting: Setting<'a>,
    depth: usize,
}

impl<'a> ProjectImport<'a> {
    /// Group the import request without resolving or reading its source.
    pub(super) fn new(
        from: &'a Path,
        specifier: &'a str,
        setting: Setting<'a>,
        depth: usize,
    ) -> Self {
        Self {
            from,
            specifier,
            setting,
            depth,
        }
    }
}

/// The resolved path, settings and depth already admitted by the import traversal.
#[derive(Clone, Copy)]
pub(super) struct ResolvedImport<'a> {
    path: &'a Path,
    setting: Setting<'a>,
    depth: usize,
}

impl<'a> ResolvedImport<'a> {
    /// Keep the resolved source identity and its analysis context together.
    pub(super) fn new(path: &'a Path, setting: Setting<'a>, depth: usize) -> Self {
        Self {
            path,
            setting,
            depth,
        }
    }
}

/// An owned export analysis and the direct active edges it observed, if any.
#[derive(Default)]
struct ExportAnalysis {
    exports: ModuleExports,
    direct_cycle_edges: Option<HashSet<PathBuf>>,
}

impl ProjectImports {
    /// Keep only an all-cut sequence of project lookups. Any other lookup invalidates it.
    fn record_cycle_edge(&mut self, cut: Option<&Path>) {
        let Some(cut) = cut else {
            self.direct_cycle_edges = None;
            return;
        };
        if !self.seen {
            self.direct_cycle_edges = Some(HashSet::new());
        }
        if let Some(edges) = self
            .direct_cycle_edges
            .as_mut()
            .filter(|edges| !edges.contains(cut))
        {
            edges.insert(cut.to_path_buf());
        }
    }
}

/// Diagnostics recorded immediately before one fresh owned export analysis.
struct RefusalSnapshot {
    confined: usize,
    manifest: usize,
    traversal: usize,
    unread: usize,
}

impl RefusalSnapshot {
    /// Capture the counters without resolving or reading another source.
    fn capture() -> Self {
        Self {
            confined: crate::lang::confinement_refusals(),
            manifest: crate::lang::manifest_refusals(),
            traversal: crate::lang::traversal_refusals(),
            unread: UNREAD_IMPORTS.with(std::cell::Cell::get),
        }
    }

    /// Whether analysis completed without adding a diagnostic that prevents reuse.
    fn unchanged(&self) -> bool {
        self.resolution_unchanged() && UNREAD_IMPORTS.with(std::cell::Cell::get) == self.unread
    }

    /// Whether resolution recorded no new refusal, even if an admitted source could not be read.
    fn resolution_unchanged(&self) -> bool {
        crate::lang::confinement_refusals() == self.confined
            && crate::lang::manifest_refusals() == self.manifest
            && crate::lang::traversal_refusals() == self.traversal
    }
}

/// A fresh analysis's recorded dependency and diagnostics, before retaining an export clone.
struct ReplayCandidate<'a> {
    edge: Option<SourceLimitEdge>,
    exports: &'a ModuleExports,
    before: RefusalSnapshot,
    unread: usize,
}

impl ReplayCandidate<'_> {
    /// Retain only the original single-child proof after its diagnostic and byte checks.
    fn within_budget(self, remaining: usize) -> Option<(RefusedExports, usize)> {
        self.edge.and_then(|edge| {
            let retained = edge
                .specifier
                .capacity()
                .saturating_add(edge.dependency.capacity())
                .saturating_add(self.exports.heap_bytes());
            if self.unread == 1 && self.before.resolution_unchanged() && retained <= remaining {
                Some((
                    RefusedExports {
                        edge,
                        exports: self.exports.clone(),
                    },
                    retained,
                ))
            } else {
                None
            }
        })
    }
}

impl ParsedImport {
    /// Hold a successful parse before its path and optional replay proof are accounted for.
    fn new(source: String, parsed: Parsed) -> Self {
        Self {
            source,
            parsed,
            refused_exports: None,
            bytes: 0,
        }
    }
}

impl Modules {
    /// Follow a project import and observe whether it was the only lookup and hit a source limit.
    pub(super) fn project_exports(
        &mut self,
        request: ProjectImport<'_>,
        imports: &mut ProjectImports,
    ) -> Option<ModuleExports> {
        self.work.source_view_read.set(true);
        let ProjectImport {
            from,
            specifier,
            setting,
            depth,
        } = request;
        let resolved = imports
            .resolved_first
            .take()
            .unwrap_or_else(|| self.sources.resolve(from, specifier, setting.root));
        let observed = resolved
            .as_deref()
            .map(|path| self.exports(path, setting, depth));
        imports.record_cycle_edge(
            resolved
                .as_deref()
                .filter(|_| matches!(observed, Some(None))),
        );
        let exports = observed.map(Option::unwrap_or_default);
        // The consumers of `last_unique_relative` all conjoin it with this summary's
        // `safe_dependency`, so a summary that cannot prove safety skips the metadata work.
        imports.last_unique_relative = exports
            .as_ref()
            .is_some_and(|summary| summary.safe_dependency)
            && resolved.as_deref().is_some_and(|file| {
                self.sources
                    .unique_relative_source(from, specifier, file, setting.root)
            });
        imports.sole_source_limit = if imports.seen {
            None
        } else {
            resolved
                .as_ref()
                .filter(|path| self.work.source_limit_refusals.contains(*path))
                .map(|dependency| SourceLimitEdge {
                    specifier: specifier.to_owned(),
                    dependency: dependency.clone(),
                })
        };
        imports.last_resolved = resolved;
        imports.seen = true;
        exports
    }

    /// Reuse unchanged owned syntax, and reuse exports only with the recorded source proof.
    fn parsed_exports(
        &mut self,
        import: ResolvedImport<'_>,
        source: String,
    ) -> Result<ExportAnalysis, crate::lang::Refusal> {
        let ResolvedImport {
            path,
            setting,
            depth,
        } = import;
        if let Some(exports) = self.retained_exports(import, &source) {
            return Ok(exports);
        }
        let mut imports = ProjectImports::default();
        let parsed = crate::lang::parse_project(path, &source, &self.sources, setting.root)?;
        let before = RefusalSnapshot::capture();
        let input = Input::new(path, &source, &parsed, setting);
        let exports = module::analyse(&input, self, depth, &mut imports).1;
        let unread = UNREAD_IMPORTS.with(std::cell::Cell::get) - before.unread;
        if self.work.refusal.is_none() && unread > 0 {
            self.retain_parse(
                path,
                ParsedImport::new(source, parsed),
                ReplayCandidate {
                    edge: imports.sole_source_limit,
                    exports: &exports,
                    before,
                    unread,
                },
            );
        }
        Ok(ExportAnalysis {
            exports,
            direct_cycle_edges: imports.direct_cycle_edges,
        })
    }

    /// Consume only an identical retained source, releasing accounting on a changed source.
    fn retained_exports(
        &mut self,
        import: ResolvedImport<'_>,
        source: &str,
    ) -> Option<ExportAnalysis> {
        let ResolvedImport {
            path,
            setting,
            depth,
        } = import;
        let (key, entry) = self.work.parsed_imports.remove_entry(path)?;
        if entry.source != source {
            self.work.retained_bytes -= entry.bytes;
            return None;
        }
        let mut imports = ProjectImports::default();
        // The caller's active-path guard prevents re-entry while the entry is borrowed.
        let replayed = entry
            .refused_exports
            .as_ref()
            .and_then(|proof| self.replay_refused_exports(import, proof, &mut imports));
        let exports = replayed.unwrap_or_else(|| {
            let input = Input::new(path, source, &entry.parsed, setting);
            module::analyse(&input, self, depth, &mut imports).1
        });
        self.work.parsed_imports.insert(key, entry);
        Some(ExportAnalysis {
            exports,
            direct_cycle_edges: imports.direct_cycle_edges,
        })
    }

    /// Charge the existing entry layout before retaining syntax or cloning a replay summary.
    fn retain_parse(&mut self, path: &Path, mut entry: ParsedImport, replay: ReplayCandidate<'_>) {
        let key = path.to_path_buf();
        entry.bytes = entry
            .parsed
            .proof_bytes()
            .saturating_add(entry.source.capacity())
            .saturating_add(key.capacity())
            .saturating_add(std::mem::size_of::<(PathBuf, ParsedImport)>());
        let remaining = MAX_IMPORT_RETAINED_BYTES - self.work.retained_bytes;
        if entry.bytes > remaining {
            return;
        }
        entry.refused_exports =
            replay
                .within_budget(remaining - entry.bytes)
                .map(|(proof, bytes)| {
                    entry.bytes += bytes;
                    proof
                });
        let bytes = entry.bytes;
        self.work.parsed_imports.insert(key, entry);
        self.work.retained_bytes += bytes;
    }

    /// Replay one direct source refusal after rechecking its resolution and depth.
    fn replay_refused_exports(
        &mut self,
        import: ResolvedImport<'_>,
        proof: &RefusedExports,
        imports: &mut ProjectImports,
    ) -> Option<ModuleExports> {
        let ResolvedImport {
            path,
            setting,
            depth,
        } = import;
        if depth >= MAX_DEPTH || self.work.replay_checks >= MAX_IMPORT_ANALYSES {
            return None;
        }
        self.work.replay_checks += 1;
        let before = RefusalSnapshot::capture();
        let resolved = self
            .sources
            .resolve(path, &proof.edge.specifier, setting.root);
        if resolved.as_ref() != Some(&proof.edge.dependency)
            || !self
                .work
                .source_limit_refusals
                .contains(&proof.edge.dependency)
            || !before.resolution_unchanged()
        {
            // The source matched exactly, so normal analysis makes this same first lookup.
            imports.resolved_first = Some(resolved);
            return None;
        }
        // The source read still counts against the byte limit. No full export analysis ran.
        self.work.analyses -= 1;
        self.record_unread_import();
        Some(proof.exports.clone())
    }
}
