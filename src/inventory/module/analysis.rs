//! Inventory analysis phases and output assembly.

use super::*;

/// Classify named mock capability before a template reader follows any module dependencies.
pub(in crate::inventory) fn runner_setup_access(input: crate::inventory::Input<'_>) -> bool {
    let access = crate::inventory::setup_access(input.parsed, input.setting);
    if !access {
        return false;
    }
    let mut module = Module::new(&input);
    module.initialize_bindings();
    module.runner_setup_access(access)
}

/// Record the module's registrations and the exported values known to register.
pub(in crate::inventory) fn analyse(
    input: &crate::inventory::Input<'_>,
    modules: &mut Modules,
    depth: usize,
    imports: &mut ProjectImports,
) -> (Inventory, ModuleExports) {
    let parent_link_bytes = modules.work.linked_summary_bytes;
    let mut module = Module::new(input);
    let mut lookup = ExportLookup {
        modules,
        imports,
        depth,
    };
    let (found, stored_builders, eager) = module.collect_registrations(&mut lookup);
    let mut recorded = module.exports(&mut lookup, &found, &stored_builders);
    let receivers_tracked = module.export_receivers_tracked(depth);
    module.record_eager_export(&found, eager, &mut recorded.names);
    let mocks = ModuleMocks {
        non_hoisted: module.non_hoisted_mock(),
        in_place: module.in_place_mocks(),
    };
    let proof = module.dependency_proof(&lookup, &mut recorded, &mocks);
    let loads = module.collection_loads(&mut lookup, &recorded.load_events, &proof);
    lookup.modules.work.linked_summary_bytes = parent_link_bytes;
    let outputs = module.site_outputs(found, &recorded.names, depth == 0);
    let unreadable_fixture_exports = module.unreadable_fixture_exports();
    let direct_unreadable_fixture = module.unreadable_fixture();
    let unreadable_fixture = direct_unreadable_fixture || module.imported_unreadable_fixture;
    let fixture_export_names = module.fixture_export_names(&unreadable_fixture_exports);
    let inventory = module.finish_inventory(
        lookup.modules,
        InventoryFacts {
            mocks,
            loads,
            outputs,
            unreadable_fixture,
        },
    );
    if direct_unreadable_fixture {
        annotate_fixture_exports(&mut recorded.names, fixture_export_names);
    }
    let mut exports = ModuleExports::new(
        recorded.names,
        recorded.conditional,
        module.exported_load_events(depth, &proof, recorded.load_events),
        proof.safe,
    );
    exports.receivers_tracked = receivers_tracked;
    (inventory, exports)
}

impl<'s> Module<'s> {
    /// Gather registration and builder facts after static links and origins have settled.
    fn collect_registrations(
        &mut self,
        lookup: &mut ExportLookup<'_>,
    ) -> (Vec<Found>, HashSet<SymbolId>, bool) {
        self.initialize_bindings();
        self.collect_links(lookup);
        let (mut stored_builders, imported_eager_load) = self.collect_origins(lookup.depth);
        self.alias_phase = AliasPhase::Settled;
        let inline_builder_load =
            self.collect_stored_sequence_task_calls(&mut stored_builders, lookup.depth);
        self.demote_untracked_builders(lookup.depth);
        let found = self.registrations();
        (
            found,
            stored_builders,
            imported_eager_load || inline_builder_load,
        )
    }

    /// Settle local binding facts without reading imports, configurations or export summaries.
    pub(super) fn initialize_bindings(&mut self) {
        self.redeclared = self.redeclarations();
        self.evaluates = crate::inventory::direct_eval(self.parsed);
        self.rewritten_globals = self.global_writes();
    }

    /// Initialize one analysis from the same borrowed source, tree, and framework settings.
    pub(super) fn new(input: &crate::inventory::Input<'s>) -> Self {
        let crate::inventory::Input {
            path,
            source,
            parsed,
            setting,
        } = *input;
        Self {
            path,
            source,
            tree: &parsed.tree,
            parsed,
            setting,
            origins: HashMap::new(),
            alias_phase: AliasPhase::Exact,
            wrappers: HashMap::new(),
            returners: HashSet::new(),
            registration_bindings: HashMap::new(),
            direct_task_calls: HashSet::new(),
            stored_test_calls: HashSet::new(),
            builder_provider: std::cell::OnceCell::new(),
            import_emission: std::cell::OnceCell::new(),
            loads: Vec::new(),
            values: HashSet::new(),
            redeclared: HashSet::new(),
            evaluates: false,
            rewritten_globals: HashSet::new(),
            mock_namespaces: std::cell::RefCell::default(),
            scanning: std::cell::Cell::new(false),
            dead_chains: std::cell::RefCell::default(),
            imported_unreadable_fixture: false,
            safe_links: HashSet::new(),
            conditional_dependency: ConditionalLoad::None,
            root_conditional: ConditionalLoad::None,
            selected_namespace_import: None,
            linked: HashMap::new(),
            links: HashMap::new(),
            erased_links: HashSet::new(),
            receivers: None,
            demoted: HashSet::new(),
        }
    }
}

/// Attach fixture refusals to names retained in the public export summary.
fn annotate_fixture_exports(exports: &mut HashMap<String, Export>, names: HashSet<String>) {
    for name in names {
        if exports.contains_key(&name) {
            exports.insert(
                unreadable_fixture_export(&name),
                Export::Wrapper(Reach::Tasks),
            );
        }
    }
}
