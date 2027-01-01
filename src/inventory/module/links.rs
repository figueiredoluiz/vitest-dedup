//! Static import retention, link summaries, and import binding provenance.

use super::*;
use crate::inventory::imports::ResolvedImport;
use crate::memory::HeapBytes;

/// Linked names shared by different spellings of the same resolved module.
type SharedExportSummaries = HashMap<PathBuf, Arc<HashMap<String, Export>>>;

impl<'s> Module<'s> {
    /// Whether a static import can survive the TypeScript transform.
    fn import_retained(&self, specifiers: &[Option<NodeId>], modules: &Modules) -> bool {
        if !self.parsed.typescript || specifiers.is_empty() {
            return true;
        }
        let tree = self.tree;
        let mut bindings = specifiers
            .iter()
            .flatten()
            .filter(|&&specifier| tree.text(specifier, "importKind") != Some("type"))
            .filter_map(|&specifier| tree.child(specifier, "local"))
            .filter_map(|local| self.declares(local));
        if bindings
            .clone()
            .any(|symbol| self.import_binding_is_read(symbol))
        {
            return true;
        }
        let emission = self.import_emission.get_or_init(|| {
            let emit = modules.emit_options(self.path, self.setting.root)?;
            let metadata = if emit.decorator_metadata && !emit.verbatim {
                self.parsed.decorator_metadata_imports()
            } else {
                HashSet::new()
            };
            Some((emit.verbatim, metadata))
        });
        emission.as_ref().is_none_or(|(verbatim, metadata)| {
            *verbatim || bindings.any(|symbol| metadata.contains(&symbol))
        })
    }

    /// A runtime read or JSX use retains the binding before any config lookup.
    fn import_binding_is_read(&self, symbol: SymbolId) -> bool {
        let tree = self.tree;
        self.parsed.jsx_imports.contains(&Some(symbol))
            || self
                .parsed
                .scopes
                .symbol(symbol)
                .references
                .iter()
                .any(|reference| {
                    reference.value
                        && reference.node.is_none_or(|node| {
                            !tree
                                .ancestors(node)
                                .any(|parent| tree.erased_declaration(parent))
                        })
                })
    }

    /// Read every module link once: the export summaries the import and export passes reuse, and
    /// what each runtime link proves about the framework receiver.
    pub(super) fn collect_links(&mut self, lookup: &mut ExportLookup<'_>) {
        let tree = self.tree;
        // Keyed by the resolved module, so every spelling of one import shares its summary.
        let mut shared = SharedExportSummaries::new();
        for statement in tree.list(tree.root(), "body").into_iter().flatten() {
            let Some(source) = tree
                .child(statement, "source")
                .and_then(|source| tree.text(source, "value"))
            else {
                continue;
            };
            if self.static_link_erased(statement, source, lookup.modules) {
                self.erased_links.insert(statement);
                continue;
            }
            if self.static_link_followed(statement, source) {
                let request = ProjectImport::new(self.path, source, self.setting, lookup.depth + 1);
                let proof = lookup.modules.project_exports(request, lookup.imports);
                if let Some(link) =
                    proof.and_then(|proof| self.retain_linked_summary(proof, lookup, &mut shared))
                {
                    self.linked.insert(statement, link);
                }
            }
        }
        self.record_runtime_links();
    }

    /// The existing TypeScript emission proof for one source-bearing link.
    fn static_link_erased(&self, statement: NodeId, source: &str, modules: &Modules) -> bool {
        let tree = self.tree;
        let dialect = self.setting.dialect;
        match tree.kind(statement) {
            "ImportDeclaration" => {
                !dialect.is_api_module(source)
                    && !self.import_retained(&tree.list(statement, "specifiers"), modules)
            }
            // Inline types are erased by the transform. An explicit empty list
            // retains the dependency load.
            "ExportNamedDeclaration" => {
                specifiers(tree, statement).is_empty()
                    && !tree.list(statement, "specifiers").is_empty()
            }
            _ => false,
        }
    }

    /// A source link eligible to read a project export summary.
    fn static_link_followed(&self, statement: NodeId, source: &str) -> bool {
        let tree = self.tree;
        let dialect = self.setting.dialect;
        match tree.kind(statement) {
            "ImportDeclaration" => {
                tree.text(statement, "importKind") != Some("type") && !dialect.is_api_module(source)
            }
            "ExportNamedDeclaration" => {
                !type_only(tree, statement) && !dialect.api_modules.contains(&source)
            }
            "ExportAllDeclaration" => {
                !type_only(tree, statement)
                    && tree.child(statement, "exported").is_none()
                    && !dialect.api_modules.contains(&source)
            }
            _ => false,
        }
    }

    /// Read the recorded resolution once and share a summary only when the facts agree.
    fn retain_linked_summary(
        &self,
        proof: ModuleExports,
        lookup: &mut ExportLookup<'_>,
        shared: &mut SharedExportSummaries,
    ) -> Option<Linked> {
        let path = lookup.imports.last_resolved.as_ref()?;
        // Only equal name tables share the same allocation and charge.
        let held = shared.get(path).filter(|&held| {
            Arc::ptr_eq(held, &proof.names) || held.as_ref() == proof.names.as_ref()
        });
        let bytes = linked_summary_bytes(&proof, path.heap_bytes(), held.is_some());
        let import = ResolvedImport::new(path, self.setting, lookup.depth + 1);
        if !lookup.modules.reserve_linked_summary(import, bytes) {
            return None;
        }
        let admitted = lookup.imports.last_unique_relative
            && proof.safe_dependency
            && lookup.modules.transform_config_known(path);
        let names = match held {
            Some(held) => Arc::clone(held),
            None => {
                #[cfg(test)]
                LINKED_SUMMARIES.with(|count| count.set(count.get() + 1));
                shared.insert(path.clone(), Arc::clone(&proof.names));
                proof.names
            }
        };
        Some(Linked {
            names,
            conditional: proof.conditional,
            load_events: proof.load_events,
            receivers_tracked: proof.receivers_tracked,
            admitted,
        })
    }
}

/// Charge link-local metadata and the name table only when it needs its own shared entry.
fn linked_summary_bytes(proof: &ModuleExports, path_bytes: usize, shared: bool) -> usize {
    let bytes = std::mem::size_of::<(NodeId, Linked)>()
        .saturating_add(proof.conditional.heap_bytes())
        .saturating_add(proof.load_events.heap_bytes());
    if shared {
        return bytes;
    }
    bytes
        .saturating_add(proof.names_heap_bytes())
        .saturating_add(std::mem::size_of::<(PathBuf, Arc<HashMap<String, Export>>)>())
        .saturating_add(path_bytes)
}
