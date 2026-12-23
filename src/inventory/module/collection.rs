//! Module collection eligibility and the retained load placeholders.

use super::*;

impl<'s> Module<'s> {
    /// Preserve both proved eager effects and the legacy conservative wrapper effect.
    pub(super) fn record_eager_export(
        &self,
        found: &[Found],
        eager_load: bool,
        exports: &mut HashMap<String, Export>,
    ) {
        if eager_load || self.has_eager_registrations(found) {
            exports.insert(ON_LOAD.to_owned(), Export::EagerLoad);
        } else if exports.get(ON_LOAD) != Some(&Export::EagerLoad) {
            // Preserve the existing conservative effect for ordinary imports: a registration
            // outside a wrapper may run in a getter, an initializer or an untracked invocation.
            let bodies = self.wrapper_bodies();
            if self.loads.iter().any(|load| load.recorded)
                || found
                    .iter()
                    .any(|(_, span, ..)| !bodies.iter().any(|body| body.contains(*span)))
            {
                exports.insert(ON_LOAD.to_owned(), Export::Wrapper(Reach::Tasks));
            }
        }
    }

    /// A top-level registration or direct initializer contributes an eager effect.
    fn has_eager_registrations(&self, found: &[Found]) -> bool {
        found.iter().any(|(call, _, kind, ..)| {
            (matches!(
                kind,
                SiteKind::Registers(Registers::Test | Registers::Suite | Registers::Bench)
            ) || self.direct_task_calls.contains(call))
                && (self.top_level_statement(*call).is_some()
                    || self.direct_module_initializer(*call))
        })
    }

    /// Carry the module's producer identities across an admitted dependency edge.
    pub(super) fn exported_load_events(
        &self,
        depth: usize,
        proof: &DependencyProof,
        mut load_events: Option<BTreeSet<PathBuf>>,
    ) -> LoadEvents {
        if depth > 0 && proof.safe {
            for load in &self.loads {
                forward_load_events(&mut load_events, load.events.paths());
            }
            if proof
                .selected_tests
                .is_some_and(|tests| tests != ModuleExpressions::None)
            {
                insert_load_event(&mut load_events, self.path);
            }
            match load_events {
                Some(events) if events.is_empty() => LoadEvents::Empty,
                Some(events) => LoadEvents::Known(events.into_iter().collect()),
                None => LoadEvents::Opaque,
            }
        } else {
            LoadEvents::Opaque
        }
    }

    /// Establish the transform and provider proof in the original gating order.
    pub(super) fn dependency_proof(
        &mut self,
        lookup: &ExportLookup<'_>,
        recorded: &mut RecordedExports,
        mocks: &ModuleMocks,
    ) -> DependencyProof {
        let depth = lookup.depth;
        let RecordedExports {
            names: exports,
            conditional,
            ..
        } = recorded;
        let selected_tests = self.selected_tests(mocks);
        let selected_branch = selected_tests == Some(ModuleExpressions::SelectedBranch);
        // A load provider and a root with a namespace-load candidate must prove their transform
        // config — the same signals the candidate-gated checks before this proof used. Every other
        // module is re-checked when a link admission consumes it, so inert dependencies (?raw
        // assets, plain barrels) never read a config their proof cannot need.
        let provider =
            exports.get(ON_LOAD) == Some(&Export::Wrapper(Reach::Tasks)) && selected_branch;
        let transform_needed = (depth > 0 && provider) || self.has_namespace_load_candidate();
        let mut transform_known =
            !transform_needed || lookup.modules.sources.transform_config_known(self.path);
        let mut safe_dependency = selected_tests.is_some() && transform_known;
        if depth > 0 && safe_dependency {
            self.record_dependency_providers(conditional, provider);
        } else if self.record_root_providers(conditional, depth, transform_needed) {
            transform_known = lookup.modules.sources.transform_config_known(self.path);
            safe_dependency = selected_tests.is_some() && transform_known;
        }
        DependencyProof {
            selected_tests,
            transform_needed,
            safe: safe_dependency,
        }
    }

    /// Preserve the providers recorded by the imports and by this dependency itself.
    fn record_dependency_providers(&self, conditional: &mut ConditionalLoad, provider: bool) {
        conditional.absorb(&self.conditional_dependency);
        if provider {
            conditional.absorb(&ConditionalLoad::One {
                through_namespace: false,
                provider: crate::normal::digest(&self.path.display().to_string()),
            });
        }
    }

    /// Record root re-exports and report whether they require a deferred transform check.
    fn record_root_providers(
        &mut self,
        conditional: &mut ConditionalLoad,
        depth: usize,
        transform_needed: bool,
    ) -> bool {
        if depth == 0 {
            self.count_root_reexports(conditional);
        }
        *conditional = ConditionalLoad::None;
        // A root that reports several providers proves its own transform config as one that
        // records a load does: a configuration local to the test file can stop collection before
        // any helper runs. What the file's own re-exports reach is counted only here, and no
        // earlier check covers a route that withholds from the first import on.
        depth == 0 && !transform_needed && self.root_conditional.withholds_unrecorded()
    }

    /// A single conditional provider whose namespace import was recorded.
    fn has_namespace_load_candidate(&self) -> bool {
        self.root_conditional.is_single_provider_through_namespace()
            && self.selected_namespace_import.is_some()
    }

    /// Admit selected module tests only after the existing mock and load restrictions.
    fn selected_tests(&self, mocks: &ModuleMocks) -> Option<ModuleExpressions> {
        (!mocks.non_hoisted
            && mocks.in_place.is_empty()
            && !self.has_untracked_loads()
            && self.framework_mocking_uses_are_tracked())
        .then(|| self.selected_module_tests())
        .flatten()
    }

    /// Check root-level re-exports that can add a provider without recording a load.
    fn count_root_reexports(&mut self, conditional: &ConditionalLoad) {
        // Providers reached only through admitted root-level star re-exports count toward
        // the single-provider check even though no import statement records them.
        // A re-export the test file declares records no load of its own either, so what it
        // reaches still stands behind none.
        self.root_conditional
            .absorb(&conditional.through_namespace());
        if self.root_conditional.is_multiple() {
            self.selected_namespace_import = None;
        }
    }

    /// Resolve namespace and legacy placeholders only when the retained dependency proof admits them.
    pub(super) fn collection_loads(
        &self,
        lookup: &mut ExportLookup<'_>,
        load_events: &Option<BTreeSet<PathBuf>>,
        proof: &DependencyProof,
    ) -> CollectionLoads {
        let depth = lookup.depth;
        // The project's configuration gates the namespace route, the report of what it withholds
        // included: where it does not prove a module registry per test file, a setup file can mock
        // the helper there, and nothing is claimed about the tests that did not run. It is read only
        // where its answer can stand in one: a file that proves no dependency records and reports
        // nothing, helpers whose loads are all recorded withhold nothing, a single provider with no
        // import to select records none, and a read that fails refuses a committed baseline.
        let records_namespace_load = self.root_conditional.is_single_provider_through_namespace()
            && self.selected_namespace_import.is_some();
        let namespace_offset = self
            .selected_namespace_import
            .filter(|_| records_namespace_load)
            .map(|import| self.tree.span(import).start);
        let reports_withheld = self.root_conditional.withholds_unrecorded();
        let reconciled_loads =
            self.reconciled_collection_loads(lookup, (load_events, namespace_offset), proof);
        let collected = depth == 0
            && proof.safe
            && (records_namespace_load || reports_withheld || reconciled_loads.is_some())
            && lookup
                .modules
                .default_module_collection(self.path, self.setting.root, self.source);
        let loads = reconciled_loads.filter(|_| collected).unwrap_or_else(|| {
            self.legacy_load_offsets(namespace_offset.filter(|_| collected))
                .collect()
        });
        CollectionLoads {
            collected,
            reports_withheld,
            offsets: loads,
        }
    }

    /// Reconcile collected loads only for a proved root whose link events were empty.
    fn reconciled_collection_loads(
        &self,
        lookup: &ExportLookup<'_>,
        recorded: (&Option<BTreeSet<PathBuf>>, Option<u32>),
        proof: &DependencyProof,
    ) -> Option<Vec<u32>> {
        let (load_events, namespace_offset) = recorded;
        let depth = lookup.depth;
        (depth == 0
            && proof.safe
            && load_events.as_ref().is_some_and(BTreeSet::is_empty)
            && matches!(self.root_conditional, ConditionalLoad::One { .. }))
        .then(|| self.reconciled_loads(namespace_offset))
        .flatten()
        .filter(|_| {
            proof.transform_needed || lookup.modules.sources.transform_config_known(self.path)
        })
    }

    /// The original import placeholders and the selected namespace placeholder, when admitted.
    fn legacy_load_offsets(&self, namespace_offset: Option<u32>) -> impl Iterator<Item = u32> + '_ {
        self.loads
            .iter()
            .filter(|load| load.recorded)
            .map(|load| load.offset)
            .chain(namespace_offset)
    }

    /// Attribute each proved load to its first import when the existing count is wrong.
    fn reconciled_loads(&self, namespace_offset: Option<u32>) -> Option<Vec<u32>> {
        let legacy_count = self.legacy_load_offsets(namespace_offset).count();
        if legacy_count == 0 {
            return None;
        }
        let mut seen = BTreeSet::new();
        let mut positions = Vec::new();
        for load in &self.loads {
            for path in load.events.paths()? {
                if seen.insert(path) {
                    if seen.len() > MAX_TRACKED_PROVIDERS {
                        return None;
                    }
                    positions.push(load.offset);
                }
            }
        }
        (positions.len() != legacy_count).then_some(positions)
    }
}
