//! Runtime call reachability and closed hook wrapper proofs.

use super::*;

/// A local function and its binding, together forming one runtime candidate.
type RuntimeFunctionBinding = (NodeId, SymbolId);

/// The callers that keep local functions at runtime and their reverse dependency edges.
#[derive(Default)]
struct RuntimeDependencies {
    functions: HashSet<NodeId>,
    remaining: Vec<(NodeId, usize)>,
    enclosed: HashMap<NodeId, Vec<usize>>,
    removed: Vec<NodeId>,
}

impl RuntimeDependencies {
    /// Record one reference whose call depends on at least one surrounding candidate.
    fn record(&mut self, function: NodeId, holders: &[NodeId]) {
        for holder in holders {
            self.enclosed
                .entry(*holder)
                .or_default()
                .push(self.remaining.len());
        }
        self.remaining.push((function, holders.len()));
    }

    /// Remove disproved candidates and revisit only the calls each one encloses.
    fn retain_runtime(self) -> HashSet<NodeId> {
        let Self {
            mut functions,
            mut removed,
            enclosed,
            mut remaining,
        } = self;
        for function in &removed {
            functions.remove(function);
        }
        while let Some(function) = removed.pop() {
            for &index in enclosed.get(&function).into_iter().flatten() {
                let (owner, count) = &mut remaining[index];
                *count -= 1;
                if *count == 0 && functions.remove(owner) {
                    removed.push(*owner);
                }
            }
        }
        functions
    }
}

impl<'s> Module<'s> {
    /// Every call or tagged template of the module whose callee registers, as it stands now. Chains
    /// found to reach no root are remembered for the scan alone.
    pub(super) fn scan(&self) -> Vec<Found> {
        self.dead_chains.borrow_mut().clear();
        self.scanning.set(true);
        let mut found = self.scan_calls();
        self.scanning.set(false);
        // Vitest collects a file before any test, row or hook callback runs, and a registration
        // made while one runs is refused or ignored, so nothing that runs only then is a site.
        let calls: HashSet<NodeId> = found
            .iter()
            .filter(|(_, _, kind, ..)| {
                matches!(
                    kind,
                    SiteKind::Registers(Registers::Test | Registers::Bench | Registers::Hook(_))
                )
            })
            .map(|(node, ..)| *node)
            .collect();
        let functions = self.runtime_functions(&calls);
        found.retain(|(node, ..)| !self.runs_at_runtime(*node, &calls, &functions));
        found
    }

    /// Whether `node` runs only while a test, row or hook callback of `calls` runs: it lies inside
    /// such a callback or inside one of `functions`.
    pub(super) fn runs_at_runtime(
        &self,
        node: NodeId,
        calls: &HashSet<NodeId>,
        functions: &HashSet<NodeId>,
    ) -> bool {
        let tree = self.tree;
        tree.ancestors(node).any(|ancestor| {
            tree.is_function(ancestor)
                && (functions.contains(&ancestor)
                    || tree
                        .outer_parent(ancestor)
                        .is_some_and(|call| calls.contains(&call)))
        })
    }

    /// The local functions that run only at runtime: a function declaration, or a `const`/`let`
    /// binding of a function, that is not exported, never reassigned, and whose every reference
    /// is the callee of a call that itself runs only at runtime (a greatest fixpoint, so a
    /// function calling itself stays in).
    pub(super) fn runtime_functions(&self, calls: &HashSet<NodeId>) -> HashSet<NodeId> {
        let candidates: Vec<_> = self
            .tree
            .nodes()
            .filter_map(|node| self.runtime_function_binding(node))
            .collect();
        let mut dependencies = RuntimeDependencies {
            functions: candidates.iter().map(|&(node, _)| node).collect(),
            ..RuntimeDependencies::default()
        };
        for (function, symbol) in candidates {
            if !self.record_runtime_references((function, symbol), calls, &mut dependencies) {
                dependencies.removed.push(function);
            }
        }
        dependencies.retain_runtime()
    }

    /// A local, unwritten function binding that may be confined to runtime call sites.
    fn runtime_function_binding(&self, node: NodeId) -> Option<RuntimeFunctionBinding> {
        let tree = self.tree;
        let exported = |node: NodeId| {
            tree.outer_parent(node).is_some_and(|parent| {
                matches!(
                    tree.kind(parent),
                    "ExportNamedDeclaration" | "ExportDefaultDeclaration"
                )
            })
        };
        let (function, id, statement) = match tree.kind(node) {
            "FunctionDeclaration" => (node, tree.child(node, "id"), node),
            "VariableDeclarator" => {
                let init = tree.child(node, "init").map(|init| tree.inner(init))?;
                let statement = tree.outer_parent(node)?;
                if !tree.is_function(init)
                    || !matches!(tree.text(statement, "kind"), Some("const" | "let"))
                {
                    return None;
                }
                (init, tree.child(node, "id"), statement)
            }
            _ => return None,
        };
        let symbol = id
            .filter(|&id| tree.kind(id) == "Identifier")
            .and_then(|id| self.declares(id))?;
        (!exported(statement) && !self.reassigned(symbol)).then_some((function, symbol))
    }

    /// Record runtime callers before removing any disproved function from the fixpoint.
    fn record_runtime_references(
        &self,
        binding: RuntimeFunctionBinding,
        calls: &HashSet<NodeId>,
        dependencies: &mut RuntimeDependencies,
    ) -> bool {
        let (function, symbol) = binding;
        let tree = self.tree;
        let references = &self.parsed.scopes.symbol(symbol).references;
        // An uncalled function keeps its sites: they are what proves what it would register.
        let span = tree.span(function);
        let runtime = references
            .iter()
            .any(|reference| !span.contains(reference.span));
        for reference in references {
            let call = reference
                .node
                .and_then(|name| self.runtime_reference_call(name));
            let Some(call) = call else {
                return false;
            };
            let Some(holders) =
                self.runtime_reference_holders(call, calls, &dependencies.functions)
            else {
                return false;
            };
            if !holders.is_empty() {
                dependencies.record(function, &holders);
            }
        }
        runtime
    }

    /// The reference itself must be the callee of a direct call.
    fn runtime_reference_call(&self, name: NodeId) -> Option<NodeId> {
        let tree = self.tree;
        tree.outer_parent(name).filter(|&call| {
            tree.kind(call) == "CallExpression"
                && tree.child(call, "callee").map(|callee| tree.inner(callee)) == Some(name)
        })
    }

    /// A known callback fixes the call at runtime, otherwise track each enclosing candidate.
    fn runtime_reference_holders(
        &self,
        call: NodeId,
        calls: &HashSet<NodeId>,
        functions: &HashSet<NodeId>,
    ) -> Option<Vec<NodeId>> {
        let tree = self.tree;
        let mut holders = Vec::new();
        for ancestor in tree.ancestors(call).filter(|&node| tree.is_function(node)) {
            if tree
                .outer_parent(ancestor)
                .is_some_and(|call| calls.contains(&call))
            {
                return Some(Vec::new());
            }
            if functions.contains(&ancestor) {
                holders.push(ancestor);
            }
        }
        (!holders.is_empty()).then_some(holders)
    }

    /// [`Self::scan`]'s walk over the calls.
    fn scan_calls(&self) -> Vec<Found> {
        let tree = self.tree;
        tree.nodes()
            .filter_map(|node| {
                if !matches!(
                    tree.kind(node),
                    "CallExpression" | "TaggedTemplateExpression"
                ) {
                    return None;
                }
                let (mut kind, chain, provenance, inline_fixture) = self.registration(node)?;
                if self.unreachable(node) {
                    return None;
                }
                // Arguments are evaluated before the call, and may register anything.
                let inert = match kind {
                    SiteKind::Wrapper(Reach::Hooks) => self.arguments_run_nothing(node),
                    SiteKind::Wrapper(Reach::Hook) => self.hook_arguments(node),
                    _ => true,
                };
                if !inert {
                    kind = SiteKind::Wrapper(Reach::Tasks);
                }
                Some((
                    node,
                    tree.span(node),
                    kind,
                    chain,
                    provenance,
                    inline_fixture,
                ))
            })
            .collect()
    }

    /// Whether `node`, or a function expression holding it, follows a `return` or `throw` in a
    /// statement list. The walk stops at a function declaration, which is hoisted and may be
    /// called. Only blocks are read, so any other way past a statement stays reachable.
    pub(super) fn unreachable(&self, node: NodeId) -> bool {
        let tree = self.tree;
        let mut inner = node;
        for outer in tree.ancestors(node) {
            if tree.kind(outer) == "FunctionDeclaration" {
                return false;
            }
            if matches!(tree.kind(outer), "BlockStatement" | "Program")
                && tree
                    .list(outer, "body")
                    .into_iter()
                    .flatten()
                    .take_while(|&statement| statement != inner)
                    .any(|statement| {
                        matches!(tree.kind(statement), "ReturnStatement" | "ThrowStatement")
                    })
            {
                return true;
            }
            inner = outer;
        }
        false
    }
}
