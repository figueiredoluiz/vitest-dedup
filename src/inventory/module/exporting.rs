//! Export identities and their recorded registration and load effects.

use super::reexports::ExportTable;
use super::*;

impl<'s> Module<'s> {
    /// Retain receiver tracking for importers when no spelled name can hide a namespace value.
    pub(super) fn export_receivers_tracked(&mut self, depth: usize) -> bool {
        // The namespace check still hides NUL-prefixed keys used for load and fixture metadata.
        depth > 0
            && self.receivers_tracked()
            && !self
                .spelled_exports()
                .iter()
                .any(|name| name.starts_with('\0'))
    }

    /// Every name this module spells in an export of its own, value or type: whether one replaces
    /// the same name from an `export *` depends on what the name erases to, which is not read here.
    pub(super) fn spelled_exports(&self) -> HashSet<String> {
        let tree = self.tree;
        let mut names = HashSet::new();
        for statement in tree.list(tree.root(), "body").into_iter().flatten() {
            match tree.kind(statement) {
                "ExportAllDeclaration" => {
                    names.extend(
                        tree.child(statement, "exported")
                            .map(|exported| export_name(tree, exported)),
                    );
                }
                "ExportNamedDeclaration" => {
                    names.extend(
                        specifiers(tree, statement)
                            .into_iter()
                            .map(|(_, exported)| export_name(tree, exported)),
                    );
                    let Some(declaration) = tree.child(statement, "declaration") else {
                        continue;
                    };
                    let bindings = tree
                        .list(declaration, "declarations")
                        .into_iter()
                        .flatten()
                        .filter_map(|declarator| tree.child(declarator, "id"))
                        .flat_map(|id| bound_symbols(tree, &self.parsed.scopes, id));
                    names.extend(
                        bindings.map(|symbol| self.parsed.scopes.symbol(symbol).name.clone()),
                    );
                    names.extend(
                        tree.child(declaration, "id")
                            .and_then(|id| tree.text(id, "name"))
                            .map(str::to_owned),
                    );
                }
                _ => {}
            }
        }
        names
    }

    /// Export names whose value registers when called, with what each may register.
    pub(super) fn exports(
        &mut self,
        lookup: &mut ExportLookup<'_>,
        registrations: &ModuleRegistrations,
        tracked_effects: bool,
    ) -> RecordedExports {
        let ModuleRegistrations {
            sites,
            stored_builders,
            eager,
        } = registrations;
        let tree = self.tree;
        let reaches = ReachIndex::new(sites.iter().map(|(_, span, kind, ..)| (*span, *kind)));
        let namespaces = (lookup.depth == 0 && tracked_effects)
            .then(|| self.root_namespace_edges())
            .flatten();
        let mut state = ExportTable::new(self.spelled_exports(), namespaces.is_some());
        for statement in tree.list(tree.root(), "body").into_iter().flatten() {
            if type_only(tree, statement) {
                continue;
            }
            match tree.kind(statement) {
                "ExportNamedDeclaration" => {
                    self.collect_named_exports(statement, stored_builders, &mut state)
                }
                "ExportDefaultDeclaration" => {
                    if let Some(export) = self.default_export(statement, &reaches) {
                        state.add("default".to_owned(), export);
                    }
                }
                "ExportAllDeclaration" => self.collect_star_export(statement, lookup, &mut state),
                _ => {}
            }
        }
        debug_assert!(
            self.linked.is_empty(),
            "linked summaries remain after exports"
        );
        self.safe_links
            .extend(std::mem::take(&mut state.safe_links));
        let root_loads =
            namespaces.and_then(|edges| self.root_namespace_loads(lookup, edges, &mut state));
        let mut recorded = state.finish(root_loads);
        self.record_eager_export(sites, *eager, &mut recorded.names);
        recorded
    }

    /// Collect a named local export or re-export from the recorded link proof.
    fn collect_named_exports(
        &mut self,
        statement: NodeId,
        stored_builders: &HashSet<SymbolId>,
        state: &mut ExportTable,
    ) {
        let tree = self.tree;
        if let Some(source) = tree
            .child(statement, "source")
            .and_then(|s| tree.text(s, "value"))
        {
            self.collect_named_reexports(statement, source, state);
            return;
        }
        let named_registers = |symbol| {
            self.exported_registration(symbol).or_else(|| {
                stored_builders
                    .contains(&symbol?)
                    .then_some(Export::StoredSequenceBuilder)
            })
        };
        if let Some(declaration) = tree.child(statement, "declaration") {
            let ids: Vec<NodeId> = match tree.kind(declaration) {
                "FunctionDeclaration" => tree.child(declaration, "id").into_iter().collect(),
                "VariableDeclaration" => tree
                    .list(declaration, "declarations")
                    .into_iter()
                    .flatten()
                    .filter_map(|declarator| tree.child(declarator, "id"))
                    .filter(|id| tree.kind(*id) == "Identifier")
                    .collect(),
                _ => Vec::new(),
            };
            for id in ids {
                if let (Some(export), Some(name)) =
                    (named_registers(self.declares(id)), tree.text(id, "name"))
                {
                    state.add(name.to_owned(), export);
                }
            }
        }
        for (local, exported) in specifiers(tree, statement) {
            if let Some(export) = named_registers(self.read(local)) {
                state.add(export_name(tree, exported), export);
            }
        }
    }

    /// The observed registration value of a binding, allowing for reassignment.
    fn exported_registration(&self, symbol: Option<SymbolId>) -> Option<Export> {
        let symbol = symbol?;
        let export = match self.wrappers.get(&symbol) {
            Some(&reach) => Export::Wrapper(reach),
            None => match self.origins.get(&symbol)? {
                Origin::Api(registers) | Origin::Derived(registers) => Export::Derived(*registers),
                Origin::Wrapper(reach) => Export::Wrapper(*reach),
                Origin::Namespace => Export::Namespace,
            },
        };
        // A reassigned binding may hold any value when an importer calls it.
        Some(if self.reassigned(symbol) {
            Export::Wrapper(Reach::Tasks)
        } else {
            export
        })
    }

    /// Resolve a default export from its existing binding or the proved callable body.
    fn default_export(&self, statement: NodeId, reaches: &ReachIndex) -> Option<Export> {
        let tree = self.tree;
        let declaration = tree.inner(tree.child(statement, "declaration")?);
        let symbol = match tree.kind(declaration) {
            "Identifier" => self.read(declaration),
            _ => tree
                .child(declaration, "id")
                .and_then(|id| self.declares(id)),
        };
        let anonymous = (tree.is_function(declaration) && tree.child(declaration, "id").is_none())
            .then(|| {
                let reach = reaches.within(tree.span(declaration))?;
                Some(if self.closed(declaration) {
                    reach
                } else {
                    Reach::Tasks
                })
            })
            .flatten();
        self.exported_registration(symbol)
            .or(anonymous.map(Export::Wrapper))
            .or_else(|| {
                self.exported_registration(self.conditional_registration_binding(declaration))
            })
            .or_else(|| self.default_expression_export(declaration))
    }

    /// A member snapshot exports callability while keeping its effects opaque to importers.
    fn default_expression_export(&self, declaration: NodeId) -> Option<Export> {
        let resolved = self.resolve(declaration)?;
        if let Origin::Wrapper(reach) = resolved.value {
            return Some(Export::Wrapper(reach));
        }
        (self.terminal_test_member(declaration, &resolved)
            && self.default_member_receiver_is_tracked(declaration))
        .then_some(Export::Derived(Registers::Test))
    }
}
