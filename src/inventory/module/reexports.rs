//! Registration exports forwarded through star and namespace declarations.

use super::*;
use std::collections::BTreeMap;

/// The source and statement of a namespace re-export.
struct SourceExport<'s> {
    statement: NodeId,
    source: &'s str,
}

/// Source-ordered export facts before explicit exports take precedence over stars.
pub(super) struct ExportTable {
    explicit: HashMap<String, Export>,
    starred: HashMap<String, Export>,
    spelled: HashSet<String>,
    stars: usize,
    conditional: ConditionalLoad,
    pub(super) safe_links: Vec<NodeId>,
    load_events: Option<BTreeSet<PathBuf>>,
    /// Preserve attribution for admitted re-exports when the root has a namespace candidate.
    root_loads: Option<Vec<(NodeId, LoadEvents)>>,
}

impl ExportTable {
    /// Initialize an export scan with the module's already spelled names.
    pub(super) fn new(spelled: HashSet<String>, track_root_loads: bool) -> Self {
        Self {
            explicit: HashMap::new(),
            starred: HashMap::new(),
            spelled,
            stars: 0,
            conditional: ConditionalLoad::None,
            safe_links: Vec::new(),
            load_events: Some(BTreeSet::new()),
            root_loads: track_root_loads.then(Vec::new),
        }
    }

    /// Record a safe link and the load events the importer can prove through it.
    fn record_load(&mut self, statement: NodeId, load_events: &LoadEvents) {
        self.safe_links.push(statement);
        forward_load_events(&mut self.load_events, load_events.paths());
        if let Some(loads) = &mut self.root_loads {
            loads.push((statement, load_events.clone()));
        }
    }

    /// Merge repeated explicit exports while excluding private and default builder markers.
    pub(super) fn add(&mut self, name: String, export: Export) {
        if export == Export::StoredSequenceBuilder && (name == "default" || name.starts_with('\0'))
        {
            return;
        }
        let held = self.explicit.entry(name).or_insert(export);
        *held = held.widest(export);
    }

    /// Add one star in source order, excluding markers that cannot be forwarded through it.
    fn add_star<'a>(&mut self, names: impl IntoIterator<Item = (&'a str, Export)>) {
        let unreadable_default = unreadable_fixture_export("default");
        for (name, export) in names {
            if export != Export::StoredSequenceBuilder
                && name != "default"
                && name != unreadable_default
            {
                let held = self.starred.get_mut(name);
                let forwarded = export.through_star(
                    held.as_deref().copied(),
                    self.stars == 0,
                    self.spelled.contains(name),
                );
                if let Some(held) = held {
                    *held = held.widest(forwarded);
                } else {
                    self.starred.insert(name.to_owned(), forwarded);
                }
            }
        }
        self.stars += 1;
    }

    /// Explicit names win, with the original eager-load override for star exports.
    pub(super) fn finish(mut self, root_loads: Option<CollectionLoads>) -> RecordedExports {
        if self.starred.get(ON_LOAD) == Some(&Export::EagerLoad) {
            self.explicit.insert(ON_LOAD.to_owned(), Export::EagerLoad);
        }
        self.starred.extend(self.explicit);
        RecordedExports {
            names: self.starred,
            conditional: self.conditional,
            load_events: self.load_events,
            root_loads,
        }
    }
}

/// The specifiers and names of one re-export from an already recorded link.
struct NamedReexports<'s, 'names> {
    source: &'s str,
    names: &'names HashMap<String, Export>,
    specifiers: Vec<(NodeId, NodeId)>,
}

impl<'s> Module<'s> {
    /// Forward named exports after existing type erasure and runtime link decisions.
    pub(super) fn collect_named_reexports(
        &mut self,
        statement: NodeId,
        source: &str,
        state: &mut ExportTable,
    ) {
        let tree = self.tree;
        let dialect = self.setting.dialect;
        let named = specifiers(tree, statement);
        // Inline types are erased. An explicit empty list still loads the dependency.
        if named.is_empty() && !tree.list(statement, "specifiers").is_empty() {
            state.safe_links.push(statement);
            return;
        }
        if let Some(module) = dialect.api_modules.iter().copied().find(|m| *m == source) {
            for (local, exported) in named {
                if let Some(registration) = dialect.registration(&export_name(tree, local)) {
                    state.add(
                        export_name(tree, exported),
                        Export::Api {
                            registers: registration.registers,
                            module,
                            name: registration.name,
                        },
                    );
                }
            }
            return;
        }
        let Some(theirs) = self.linked.remove(&statement) else {
            return;
        };
        if theirs.admitted {
            state.record_load(statement, &theirs.load_events);
        }
        if let Some(&load) = theirs.names.get(ON_LOAD) {
            state.add(ON_LOAD.to_owned(), load);
        }
        if theirs.admitted {
            state.conditional.absorb(&theirs.conditional);
        }
        let link = NamedReexports {
            source,
            names: &theirs.names,
            specifiers: named,
        };
        self.forward_named_reexports(link, state);
    }

    /// Forward the resolved specifier identity and any matching fixture refusal.
    fn forward_named_reexports(&self, link: NamedReexports<'_, '_>, state: &mut ExportTable) {
        let tree = self.tree;
        for (local, exported) in link.specifiers {
            let local = export_name(tree, local);
            let exported = export_name(tree, exported);
            if let Some(&export) = link.names.get(&local).filter(|&&export| match export {
                Export::StoredSequenceBuilder => {
                    self.isolated_builder_dependency() == Some(link.source)
                }
                Export::EagerLoad => false,
                _ => true,
            }) {
                state.add(exported.clone(), export);
            }
            if link.names.contains_key(&unreadable_fixture_export(&local)) {
                state.add(
                    unreadable_fixture_export(&exported),
                    Export::Wrapper(Reach::Tasks),
                );
            }
        }
    }

    /// Resolve a namespace re-export or add the recorded stars in declaration order.
    pub(super) fn collect_star_export(
        &mut self,
        statement: NodeId,
        lookup: &mut ExportLookup<'_>,
        state: &mut ExportTable,
    ) {
        let tree = self.tree;
        let dialect = self.setting.dialect;
        let Some(source) = tree
            .child(statement, "source")
            .and_then(|s| tree.text(s, "value"))
        else {
            return;
        };
        if let Some(name) = tree.child(statement, "exported") {
            if dialect.is_api_module(source) {
                state.add(export_name(tree, name), Export::Namespace);
            } else if lookup.depth > 0 {
                self.collect_namespace_reexport(SourceExport { statement, source }, lookup, state);
            }
            return;
        }
        self.merge_star_names(statement, source, state);
    }

    /// Consume the registering names of an ordinary star. Only admitted edges contribute load facts.
    fn merge_star_names(&mut self, statement: NodeId, source: &str, state: &mut ExportTable) {
        let dialect = self.setting.dialect;
        if let Some(module) = dialect.api_modules.iter().copied().find(|m| *m == source) {
            // Preserve last-write precedence if a custom dialect repeats a registration name.
            let names: HashMap<_, _> = dialect
                .registrations
                .iter()
                .map(|registration| {
                    (
                        registration.name,
                        Export::Api {
                            registers: registration.registers,
                            module,
                            name: registration.name,
                        },
                    )
                })
                .collect();
            state.add_star(names);
            return;
        }

        let link = self.linked.remove(&statement);
        if let Some(proof) = link.as_ref().filter(|proof| proof.admitted) {
            state.record_load(statement, &proof.load_events);
            // Providers behind an unproved star edge stay uncounted.
            state.conditional.absorb(&proof.conditional);
        }
        // An unresolved ordinary star still occupies its position in the merge order.
        state.add_star(link.iter().flat_map(|proof| {
            proof
                .names
                .iter()
                .map(|(name, &export)| (name.as_str(), export))
        }));
    }

    /// Propagate load effects behind a namespace edge only after its existing admission proof.
    fn collect_namespace_reexport(
        &self,
        edge: SourceExport<'_>,
        lookup: &mut ExportLookup<'_>,
        state: &mut ExportTable,
    ) {
        let SourceExport { statement, source } = edge;
        let Some((theirs, admitted_edge)) = self.namespace_source(source, lookup) else {
            return;
        };
        if admitted_edge {
            state.record_load(statement, &theirs.load_events);
        }
        // A namespace member still needs its own callability proof, so
        // only an eager load crosses. The forwarded load is the
        // dependency's own registration: a provider it reaches through a
        // namespace re-export stays uncounted, and one its own imports
        // already load stays covered.
        let eager = theirs.names.get(ON_LOAD) == Some(&Export::EagerLoad);
        if eager {
            state.add(ON_LOAD.to_owned(), Export::EagerLoad);
        }
        if admitted_edge {
            let forwarded = if eager {
                theirs.conditional
            } else {
                theirs.conditional.through_namespace()
            };
            state.conditional.absorb(&forwarded);
        }
    }

    /// Reuse the confined resolver and admission result for a runtime namespace source.
    fn namespace_source(
        &self,
        source: &str,
        lookup: &mut ExportLookup<'_>,
    ) -> Option<(ModuleExports, bool)> {
        let request = ProjectImport::new(self.path, source, self.setting, lookup.depth + 1);
        let theirs = lookup.modules.project_exports(request, lookup.imports)?;
        let admitted_edge = lookup.imports.last_unique_relative
            && theirs.safe_dependency
            && lookup
                .imports
                .last_resolved
                .as_deref()
                .is_some_and(|dependency| lookup.modules.transform_config_known(dependency));
        Some((theirs, admitted_edge))
    }

    /// Append complete namespace events and report eligibility for the legacy eager fallback.
    pub(super) fn record_root_namespace_events(
        &self,
        lookup: &mut ExportLookup<'_>,
        namespaces: &BTreeMap<NodeId, &'s str>,
        reexports: &mut Vec<(NodeId, LoadEvents)>,
    ) -> Option<bool> {
        let previous_count = reexports.len();
        let mut legacy_eager = namespaces.len() == 1 && reexports.is_empty();
        for (&statement, &source) in namespaces {
            let (theirs, true) = self.namespace_source(source, lookup)? else {
                return None;
            };
            legacy_eager = legacy_eager
                && theirs.is_direct_eager_producer(lookup.imports.last_resolved.as_deref());
            if !theirs.load_events.paths()?.is_empty() {
                reexports.push((statement, theirs.load_events));
            }
        }
        (reexports.len() != previous_count).then_some(legacy_eager)
    }

    /// Gate complete namespace producer counts on the root's transform and collection configuration.
    pub(super) fn root_namespace_loads(
        &self,
        lookup: &mut ExportLookup<'_>,
        namespaces: BTreeMap<NodeId, &'s str>,
        state: &mut ExportTable,
    ) -> Option<CollectionLoads> {
        let offsets = self.root_producer_offsets(lookup, namespaces, state.root_loads.take()?)?;
        if self.root_conditional == ConditionalLoad::None
            && state.conditional == ConditionalLoad::None
            && offsets.iter().copied().eq(self.legacy_load_offsets(None))
        {
            return None;
        }
        (lookup.modules.transform_config_known(self.path)
            && lookup
                .modules
                .default_module_collection(self.path, self.setting.root, self.source))
        .then_some(CollectionLoads {
            collected: true,
            reports_withheld: false,
            offsets,
        })
    }
}
