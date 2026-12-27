//! Registration values and load effects recorded from retained imports.

use super::*;

/// Imports that may supply a stored builder or register tasks during evaluation.
#[derive(Default)]
struct ImportedOrigins<'s> {
    builders: Vec<(&'s str, SymbolId)>,
    eager: bool,
}

/// The source and linked names shared by the specifiers of one retained import.
struct ImportBindings<'s, 'exports> {
    source: &'s str,
    api: bool,
    names: Option<&'exports HashMap<String, Export>>,
}

impl<'s> Module<'s> {
    /// Records which imported bindings are the API, its namespace, or a wrapper another module
    /// exports, then the aliases derived from them. Returns proved stored imports and the eager
    /// task effect of loading a dependency or calling an imported builder during evaluation.
    pub(super) fn collect_origins(&mut self, depth: usize) -> (HashSet<SymbolId>, bool) {
        let tree = self.tree;
        let mut origins = ImportedOrigins::default();
        for statement in tree.list(tree.root(), "body").into_iter().flatten() {
            self.collect_import_origin(statement, depth, &mut origins);
        }
        self.collect_aliases();
        if self
            .registration_bindings
            .values()
            .any(|binding| matches!(binding, RegistrationBinding::Alias(Some(_))))
        {
            self.alias_phase = AliasPhase::Proved;
            self.collect_aliases();
        }
        self.follow_imported_builders(origins, depth)
    }

    /// Record the effects and bindings of one retained import in source order.
    fn collect_import_origin(
        &mut self,
        statement: NodeId,
        depth: usize,
        origins: &mut ImportedOrigins<'s>,
    ) {
        let tree = self.tree;
        if tree.kind(statement) != "ImportDeclaration"
            || tree.text(statement, "importKind") == Some("type")
        {
            return;
        }
        let Some(source) = tree
            .child(statement, "source")
            .and_then(|s| tree.text(s, "value"))
        else {
            return;
        };
        let api = self.setting.dialect.is_api_module(source);
        let specifiers = tree.list(statement, "specifiers");
        let offset = tree.span(statement).start;
        if self.erased_links.contains(&statement) {
            self.safe_links.insert(statement);
            return;
        }
        let (wrapper_exports, conditional, events) =
            self.import_effects(statement, api, specifiers.is_empty());
        let load = wrapper_exports
            .as_ref()
            .and_then(|exports| exports.get(ON_LOAD).copied());
        self.record_import_provider(statement, depth, &conditional);
        origins.eager |= self.record_import_load(offset, load, events);
        if !api
            && wrapper_exports
                .as_ref()
                .is_none_or(|exports| exports.is_empty())
        {
            return;
        }
        let context = ImportBindings {
            source,
            api,
            names: wrapper_exports.as_deref(),
        };
        for specifier in specifiers.into_iter().flatten() {
            self.collect_import_binding(specifier, &context, &mut origins.builders);
        }
    }

    /// Keep a load placeholder only if it or its producers are known.
    fn record_import_load(
        &mut self,
        offset: u32,
        load: Option<Export>,
        events: LoadEvents,
    ) -> bool {
        if load.is_none() && matches!(events, LoadEvents::Empty) {
            return false;
        }
        self.loads.push(ImportLoad {
            offset,
            events,
            recorded: load.is_some(),
        });
        load == Some(Export::EagerLoad)
    }

    /// Reuse the linked summary, preserving the import's distinction between opaque and empty loads.
    fn import_effects(
        &mut self,
        statement: NodeId,
        api: bool,
        no_specifiers: bool,
    ) -> (
        Option<Arc<HashMap<String, Export>>>,
        ConditionalLoad,
        LoadEvents,
    ) {
        let proof = if api {
            None
        } else {
            self.linked.get(&statement).cloned().flatten()
        };
        if let Some(proof) = proof {
            let empty_named =
                no_specifiers && !self.parsed.is_bare_import(self.tree.span(statement).start);
            let admitted = proof.admitted && !empty_named;
            if admitted {
                self.safe_links.insert(statement);
            }
            (
                Some(proof.names),
                proof.conditional,
                if admitted {
                    proof.load_events
                } else {
                    LoadEvents::Opaque
                },
            )
        } else {
            (None, ConditionalLoad::None, LoadEvents::Empty)
        }
    }

    /// Select the first source-ordered import of a single provider while retaining competing loads.
    fn record_import_provider(
        &mut self,
        statement: NodeId,
        depth: usize,
        conditional: &ConditionalLoad,
    ) {
        if depth == 0 {
            if *conditional != ConditionalLoad::None {
                self.root_conditional.absorb(conditional);
                if self.root_conditional.is_multiple() {
                    self.selected_namespace_import = None;
                } else if self.selected_namespace_import.is_none()
                    && conditional.is_single_provider_through_namespace()
                {
                    // The first import whose evaluation loads the provider: every later one
                    // finds the module already in the registry's cache. An import that also
                    // forwards an eager load keeps both, since that load is the dependency's
                    // own registration and the namespace star still evaluates the provider.
                    self.selected_namespace_import = Some(statement);
                }
            }
        } else {
            self.conditional_dependency.absorb(conditional);
        }
    }

    /// Resolve one runtime import specifier using its existing summary or the framework dialect.
    fn collect_import_binding(
        &mut self,
        specifier: NodeId,
        context: &ImportBindings<'s, '_>,
        stored_imports: &mut Vec<(&'s str, SymbolId)>,
    ) {
        let tree = self.tree;
        if tree.text(specifier, "importKind") == Some("type") {
            return;
        }
        let Some(symbol) = tree
            .child(specifier, "local")
            .and_then(|local| self.declares(local))
        else {
            return;
        };
        let Some(name) = self.import_binding_name(specifier, symbol, context) else {
            return;
        };
        let named = tree.kind(specifier) == "ImportSpecifier";
        if let Some(exports) = context.names {
            self.imported_unreadable_fixture |=
                exports.contains_key(&unreadable_fixture_export(&name));
            let export = exports.get(&name).copied();
            self.record_linked_origin(symbol, export);
            if export == Some(Export::StoredSequenceBuilder)
                && named
                && name != "default"
                && !self.reassigned(symbol)
            {
                stored_imports.push((context.source, symbol));
            }
        } else {
            self.record_framework_import(symbol, &name, named);
        }
    }

    /// Read a named or default binding, and record namespace effects at the specifier.
    fn import_binding_name(
        &mut self,
        specifier: NodeId,
        symbol: SymbolId,
        context: &ImportBindings<'s, '_>,
    ) -> Option<String> {
        let tree = self.tree;
        match tree.kind(specifier) {
            "ImportSpecifier" => tree
                .child(specifier, "imported")
                .map(|name| export_name(tree, name)),
            "ImportDefaultSpecifier" => Some("default".to_owned()),
            "ImportNamespaceSpecifier" => {
                if context.api {
                    self.origins.insert(symbol, Origin::Namespace);
                } else if let Some(exports) = context.names {
                    self.collect_namespace_task_calls(symbol, exports);
                }
                None
            }
            _ => None,
        }
    }

    /// Preserve a linked value's existing origin without widening opaque load markers.
    fn record_linked_origin(&mut self, symbol: SymbolId, export: Option<Export>) {
        let origin = match export {
            Some(Export::Namespace) => Origin::Namespace,
            Some(Export::Api { registers, .. }) => Origin::Api(registers),
            Some(Export::Wrapper(reach)) => Origin::Wrapper(reach),
            Some(Export::Derived(registers)) => Origin::Derived(registers),
            Some(Export::StoredSequenceBuilder | Export::EagerLoad) | None => return,
        };
        self.origins.insert(symbol, origin);
    }

    /// Retain framework provenance for an unwritten named registration import.
    fn record_framework_import(&mut self, symbol: SymbolId, name: &str, named: bool) {
        if let Some(registers) = self.api(name) {
            self.origins.insert(symbol, Origin::Api(registers));
            if named && !self.reassigned(symbol) {
                self.registration_bindings
                    .insert(symbol, RegistrationBinding::FrameworkImport);
            }
        }
    }

    /// Retain calls to admitted stored imports and the earliest call that executes on load.
    fn follow_imported_builders(
        &mut self,
        origins: ImportedOrigins<'s>,
        depth: usize,
    ) -> (HashSet<SymbolId>, bool) {
        let tree = self.tree;
        let mut builders = HashSet::new();
        if origins.builders.is_empty() {
            return (builders, origins.eager);
        }
        let provider = self.isolated_builder_dependency();
        let mut first_load_call = None;
        for (source, symbol) in origins.builders {
            if provider != Some(source) {
                continue;
            }
            builders.insert(symbol);
            let calls = self
                .parsed
                .scopes
                .symbol(symbol)
                .references
                .iter()
                .filter_map(|reference| direct_call(tree, reference.node?));
            if depth == 0 {
                self.direct_task_calls.extend(calls);
            } else {
                first_load_call = calls
                    .filter(|&call| {
                        self.top_level_statement(call).is_some()
                            || self.direct_module_initializer(call)
                    })
                    .chain(first_load_call)
                    .min_by_key(|&call| tree.span(call).start);
            }
        }
        // A preceding top-level terminator also blocks every later direct call.
        let registers_on_load = first_load_call.is_some_and(|call| !self.unreachable(call));
        (builders, origins.eager || registers_on_load)
    }

    /// Match direct invocations against the same export summaries named imports use. A read of a
    /// member as a value supplies no proof about what a later call of that value would do.
    fn collect_namespace_task_calls(
        &mut self,
        symbol: SymbolId,
        exports: &HashMap<String, Export>,
    ) {
        if self.reassigned(symbol) {
            return;
        }
        let tree = self.tree;
        let binding = self.parsed.scopes.symbol(symbol);
        self.direct_task_calls
            .extend(binding.references.iter().filter_map(|reference| {
                let read = reference.node?;
                let member = callee_link(tree, tree.outer_parent(read)?)?;
                let CalleeLinkKind::Member(Some(name)) = member.kind else {
                    return None;
                };
                if tree.inner(member.input) != read
                    || tree.flag(member.node, "optional")
                    || name.starts_with('\0')
                    || exports.get(name) != Some(&Export::Wrapper(Reach::Tasks))
                {
                    return None;
                }
                direct_call(tree, member.node)
            }));
    }
}
