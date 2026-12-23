//! Caller-visible sites, labels and escapes from recorded registrations.

use super::*;

impl<'s> Module<'s> {
    /// Carry the same scan to both output readers, retaining their original order.
    pub(super) fn site_outputs(
        &self,
        found: Vec<Found>,
        exports: &HashMap<String, Export>,
    ) -> SiteOutputs {
        let calls: HashMap<NodeId, SiteKind> = found
            .iter()
            .map(|(node, _, kind, ..)| (*node, *kind))
            .collect();
        let escapes = self.escapes(
            &calls,
            matches!(exports.get("default"), Some(Export::Wrapper(_))),
        );
        let sites = found
            .into_iter()
            .map(|(node, span, kind, chain, provenance)| {
                let callee = self.callee(node);
                let selected = (kind == SiteKind::Registers(Registers::Test))
                    .then(|| self.pure_sequence_test(node, callee))
                    .flatten()
                    .map(|(selected, _)| selected);
                let (position, from) = if let Some(selected) = selected {
                    let from = self.tree.span(selected).start;
                    let position = self
                        .tree
                        .call_arguments_start(self.source, node)
                        .unwrap_or(from);
                    (position, from)
                } else {
                    let position = self.v8_position(callee);
                    (position, self.mapped_from(callee).unwrap_or(position))
                };
                Site {
                    node,
                    span,
                    kind,
                    chain,
                    member: self.registration_member(callee),
                    provenance,
                    title: self.title(node),
                    position,
                    from,
                    labels: self.labels(node, &calls),
                }
            })
            .collect();
        SiteOutputs { sites, escapes }
    }

    /// Finish the caller-visible inventory with recorded proof state and rule-facing outputs.
    pub(super) fn finish_inventory(
        &mut self,
        modules: &Modules,
        facts: InventoryFacts,
    ) -> Inventory {
        let InventoryFacts {
            mocks:
                ModuleMocks {
                    non_hoisted: non_hoisted_mock,
                    in_place: in_place_mocks,
                },
            loads,
            outputs: SiteOutputs { sites, escapes },
            unreadable_fixture,
        } = facts;
        let setup_access = crate::inventory::setup_access(self.parsed, self.setting);
        let runner_setup_access = setup_access
            && (self.has_untracked_loads()
                || !self.framework_mocking_uses_are_tracked()
                || crate::inventory::setup::with_tracked_mocking(self.parsed, self.setting));
        Inventory {
            // Every provider the file's imports and re-exports reach is evaluated, but how many
            // tests several distinct helpers register together is not read, so a file that reaches
            // several reports that the tests behind them are not counted.
            multiple_conditional_loads: loads.collected && loads.reports_withheld,
            conditional_provider_limit: loads.collected
                && matches!(
                    self.root_conditional,
                    ConditionalLoad::Multiple {
                        overflowing: true,
                        ..
                    }
                ),
            imports_limited: modules.work.refusal.is_some(),
            import_limit: modules.work.refusal.clone(),
            direct_eval: self.evaluates,
            non_hoisted_mock,
            in_place_mocks,
            unreadable_mock_factory: self.unreadable_mock_factory(),
            unreadable_fixture,
            setup_access,
            runner_setup_access,
            sites,
            loads: loads.offsets,
            escapes,
            registration_values: std::mem::take(&mut self.values),
        }
    }

    /// The title, when the first argument is a string the source spells.
    fn title(&self, call: NodeId) -> Option<String> {
        let tree = self.tree;
        let first = tree.inner(tree.list(call, "arguments").first().copied()??);
        // Every test the suite holds copies its title, so a long one is not read.
        if !crate::lang::limits::text_fits(tree, first) {
            return None;
        }
        match tree.kind(first) {
            "Literal" => tree.text(first, "value").map(str::to_owned),
            "TemplateLiteral" if tree.list(first, "expressions").is_empty() => {
                let quasi = tree.list(first, "quasis").first().copied()??;
                crate::lang::limits::cooked(tree, quasi).map(str::to_owned)
            }
            _ => None,
        }
    }

    /// Where V8 places a call in a stack frame (see [`Site::position`]).
    fn v8_position(&self, callee: NodeId) -> u32 {
        let tree = self.tree;
        let inner = tree.inner(callee);
        match tree.kind(inner) {
            "MemberExpression" if !tree.flag(inner, "computed") => tree
                .child(inner, "property")
                .map_or(tree.span(inner).start, |property| tree.span(property).start),
            "CallExpression" | "TaggedTemplateExpression" => {
                let end = tree.span(callee).end as usize;
                self.source[end..]
                    .find('(')
                    .map_or(end as u32, |offset| (end + offset) as u32)
            }
            _ => tree.span(inner).start,
        }
    }

    /// For a call of a call or tagged template, where the callee starts.
    fn mapped_from(&self, callee: NodeId) -> Option<u32> {
        matches!(
            self.tree.kind(self.tree.inner(callee)),
            "CallExpression" | "TaggedTemplateExpression"
        )
        .then(|| self.tree.span(callee).start)
    }

    /// Whether a selected sequence value reaches an already recorded wrapper destination.
    /// Selection does not discharge member reads, assignments or awaiting their result.
    fn accounted_sequence_read(
        &self,
        read: NodeId,
        calls: &HashMap<NodeId, SiteKind>,
        default_wrapper: bool,
    ) -> bool {
        let tree = self.tree;
        let mut current = read;
        let mut sequence = false;
        while let Some(parent) = tree.parent(current) {
            if tree.selects_value(parent, current) {
                sequence |= tree.sequence_result(parent).is_some();
                current = parent;
            } else if value_role(tree, parent, current) == ValueRole::Transparent {
                current = parent;
            } else {
                if !sequence {
                    return false;
                }
                return match value_role(tree, parent, current) {
                    ValueRole::Callee(CalleeLinkKind::Call | CalleeLinkKind::Tagged) => {
                        matches!(calls.get(&parent), Some(SiteKind::Wrapper(_)))
                    }
                    ValueRole::Initializer => tree
                        .child(parent, "id")
                        .filter(|&id| tree.kind(id) == "Identifier")
                        .and_then(|id| self.declares(id))
                        .and_then(|symbol| self.origins.get(&symbol))
                        .is_some_and(|origin| matches!(origin, Origin::Wrapper(_))),
                    ValueRole::Exported => default_wrapper,
                    _ => false,
                };
            }
        }
        false
    }

    /// Registration functions read as values rather than called.
    fn escapes(&self, calls: &HashMap<NodeId, SiteKind>, default_wrapper: bool) -> Vec<Escape> {
        let sequence_reads = self.sequence_registration_reads(calls);
        let mut escapes = Vec::new();
        for read in self.registration_reads() {
            if sequence_reads.contains(&read) {
                continue;
            }
            let (current, role) = self.registration_read_use(read);
            let escaped = !matches!(
                role,
                ValueRole::Callee(CalleeLinkKind::Call | CalleeLinkKind::Tagged)
                    | ValueRole::Initializer
                    | ValueRole::Exported
                    | ValueRole::UnaryOperand
            );
            if escaped && !self.accounted_sequence_read(read, calls, default_wrapper) {
                escapes.push(self.escape(current));
            }
        }
        self.collect_demoted_escapes(calls, &mut escapes);
        escapes.sort_by_key(|escape| escape.offset);
        escapes
    }

    /// The only runtime read in a proved sequence callee is its selected identifier.
    fn sequence_registration_reads(&self, calls: &HashMap<NodeId, SiteKind>) -> HashSet<NodeId> {
        let tree = self.tree;
        calls
            .iter()
            .filter(|&(_, &kind)| kind == SiteKind::Registers(Registers::Test))
            .filter_map(|(&call, _)| {
                let callee = self.callee(call);
                self.pure_sequence_test(call, callee).map(|_| callee)
            })
            .flat_map(|callee| tree.descendants(callee))
            .filter(|&node| tree.kind(node) == "Identifier")
            .collect()
    }

    /// Collect escapes from demoted builders that may still execute during collection.
    fn collect_demoted_escapes(
        &self,
        calls: &HashMap<NodeId, SiteKind>,
        escapes: &mut Vec<Escape>,
    ) {
        // A demoted builder may hold anything: each read of one that runs while the file is
        // collected may register tests. One that runs only inside a test or hook callback
        // registers nothing Vitest keeps, as `scan` already holds for sites. Demotion means a
        // receiver member may be replaced, so only a call of the framework's own registration
        // function, which no member write replaces, is trusted to defer its callback.
        let scopes = &self.parsed.scopes;
        let tasks: HashSet<NodeId> = calls
            .iter()
            .filter(|&(&call, kind)| {
                matches!(
                    kind,
                    SiteKind::Registers(Registers::Test | Registers::Bench | Registers::Hook(_))
                ) && self.framework_registration_callee(call)
            })
            .map(|(&call, _)| call)
            .collect();
        let functions = if self.demoted.is_empty() {
            HashSet::new()
        } else {
            self.runtime_functions(&tasks)
        };
        for read in self
            .demoted
            .iter()
            .flat_map(|&symbol| scopes.symbol(symbol).references.iter())
            .filter_map(|reference| reference.node)
        {
            if !self.type_name(read)
                && !matches!(self.registration_read_use(read).1, ValueRole::Exported)
                && !self.runs_at_runtime(read, &tasks, &functions)
            {
                escapes.push(self.escape(read));
            }
        }
    }

    /// The read at `node`, as an escape: where it is and its text, cut to 80 characters.
    fn escape(&self, node: NodeId) -> Escape {
        let span = self.tree.span(node);
        Escape {
            offset: span.start,
            text: self.source[span.start as usize..span.end as usize]
                .chars()
                .take(80)
                .collect(),
        }
    }

    /// The lexical facts around a site, innermost first.
    fn labels(&self, node: NodeId, calls: &HashMap<NodeId, SiteKind>) -> Vec<Label> {
        let tree = self.tree;
        let mut labels = Vec::new();
        for ancestor in tree.ancestors(node) {
            let label = match tree.kind(ancestor) {
                "ForStatement" | "ForInStatement" | "ForOfStatement" | "WhileStatement"
                | "DoWhileStatement" => Label::Loop,
                "IfStatement"
                | "ConditionalExpression"
                | "LogicalExpression"
                | "SwitchStatement" => Label::Conditional,
                "TryStatement" => Label::Try,
                _ if tree.is_function(ancestor) => self.function_label(ancestor, calls),
                _ => continue,
            };
            if !labels.contains(&label) {
                labels.push(label);
            }
        }
        labels
    }

    /// Classify which callback boundary encloses the registration.
    fn function_label(&self, function: NodeId, calls: &HashMap<NodeId, SiteKind>) -> Label {
        let tree = self.tree;
        match tree.outer_parent(function) {
            Some(call) if tree.kind(call) == "CallExpression" && calls.contains_key(&call) => {
                Label::RegistrationBody
            }
            Some(call) if tree.kind(call) == "CallExpression" => Label::Callback,
            _ => Label::Function,
        }
    }
}
