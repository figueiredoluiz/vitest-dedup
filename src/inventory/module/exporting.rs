//! Export identities and their recorded registration and load effects.

use super::reexports::ExportTable;
use super::*;

impl<'s> Module<'s> {
    /// Publish receiver tracking only when no source-spelled marker can hide a value.
    pub(super) fn record_receiver_export(
        &mut self,
        depth: usize,
        exports: &mut HashMap<String, Export>,
    ) {
        // String-literal export names may spell a marker; only this module's own proof sets it. A
        // spelled `\0` name would also hide a value from the importer's namespace check.
        exports.remove(RECEIVER_TRACKED);
        if depth > 0
            && self.receivers_tracked()
            && !self
                .spelled_exports()
                .iter()
                .any(|name| name.starts_with('\0'))
        {
            exports.insert(RECEIVER_TRACKED.to_owned(), Export::Wrapper(Reach::Hooks));
        }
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
        found: &[Found],
        stored_builders: &HashSet<SymbolId>,
    ) -> RecordedExports {
        let tree = self.tree;
        let reaches = ReachIndex::new(found.iter().map(|(_, span, kind, ..)| (*span, *kind)));
        let mut state = ExportTable::new(self.spelled_exports());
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
        let safe_links = std::mem::take(&mut state.safe_links);
        let recorded = state.finish();
        self.safe_links.extend(safe_links);
        recorded
    }

    /// Collect a named local export or re-export from the recorded link proof.
    fn collect_named_exports(
        &self,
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
            .or_else(|| match self.value_origin(declaration) {
                Some(Origin::Wrapper(reach)) => Some(Export::Wrapper(reach)),
                _ => None,
            })
    }
}
