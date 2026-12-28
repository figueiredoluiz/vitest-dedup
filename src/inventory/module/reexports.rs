//! Registration exports forwarded through star and namespace declarations.

use super::*;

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
}

impl ExportTable {
    /// Initialize an export scan with the module's already spelled names.
    pub(super) fn new(spelled: HashSet<String>) -> Self {
        Self {
            explicit: HashMap::new(),
            starred: HashMap::new(),
            spelled,
            stars: 0,
            conditional: ConditionalLoad::None,
            safe_links: Vec::new(),
            load_events: Some(BTreeSet::new()),
        }
    }

    /// Record a safe link and the load events the importer can prove through it.
    fn record_load(&mut self, statement: NodeId, load_events: &LoadEvents) {
        self.safe_links.push(statement);
        forward_load_events(&mut self.load_events, load_events.paths());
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
    fn add_star(&mut self, theirs: HashMap<String, Export>) {
        for (name, export) in theirs {
            if export != Export::StoredSequenceBuilder
                && name != "default"
                && name != RECEIVER_TRACKED
                && name != unreadable_fixture_export("default")
            {
                let forwarded = export.through_star(
                    self.starred.get(&name).copied(),
                    self.stars == 0,
                    self.spelled.contains(&name),
                );
                let held = self.starred.entry(name).or_insert(forwarded);
                *held = held.widest(forwarded);
            }
        }
        self.stars += 1;
    }

    /// Explicit names win, with the original eager-load override for star exports.
    pub(super) fn finish(mut self) -> RecordedExports {
        if self.starred.get(ON_LOAD) == Some(&Export::EagerLoad) {
            self.explicit.insert(ON_LOAD.to_owned(), Export::EagerLoad);
        }
        self.starred.extend(self.explicit);
        RecordedExports {
            names: self.starred,
            conditional: self.conditional,
            load_events: self.load_events,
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
        &self,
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
        let Some(theirs) = self.linked.get(&statement).cloned().flatten() else {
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
        &self,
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
        let theirs = self.star_names(statement, source, state);
        state.add_star(theirs);
    }

    /// The registering names of an ordinary star; only admitted edges contribute load facts.
    fn star_names(
        &self,
        statement: NodeId,
        source: &str,
        state: &mut ExportTable,
    ) -> HashMap<String, Export> {
        let dialect = self.setting.dialect;
        if let Some(module) = dialect.api_modules.iter().copied().find(|m| *m == source) {
            dialect
                .registrations
                .iter()
                .map(|registration| {
                    (
                        registration.name.to_owned(),
                        Export::Api {
                            registers: registration.registers,
                            module,
                            name: registration.name,
                        },
                    )
                })
                .collect()
        } else {
            self.linked
                .get(&statement)
                .cloned()
                .flatten()
                .map(|proof| {
                    if proof.admitted {
                        state.record_load(statement, &proof.load_events);
                        // Providers behind an unproved star edge stay uncounted.
                        state.conditional.absorb(&proof.conditional);
                    }
                    Arc::unwrap_or_clone(proof.names)
                })
                .unwrap_or_default()
        }
    }

    /// Propagate load effects behind a namespace edge only after its existing admission proof.
    fn collect_namespace_reexport(
        &self,
        edge: SourceExport<'_>,
        lookup: &mut ExportLookup<'_>,
        state: &mut ExportTable,
    ) {
        let SourceExport { statement, source } = edge;
        let request = ProjectImport::new(self.path, source, self.setting, lookup.depth + 1);
        let Some(theirs) = lookup.modules.project_exports(request, lookup.imports) else {
            return;
        };
        let admitted_edge = lookup.imports.last_unique_relative
            && theirs.safe_dependency
            && lookup
                .imports
                .last_resolved
                .as_deref()
                .is_some_and(|dependency| {
                    lookup.modules.sources.transform_config_known(dependency)
                });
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
}
