//! Recorded intrinsic mock operations for closed lifecycle proofs.

mod factory;
mod instances;

use super::*;
use crate::framework::{MockOperation, MockReset};

#[cfg(test)]
thread_local! {
    static WORK: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) };
}

/// Per-thread measurements make warm-cache and linear-boundary properties independent of peers.
#[cfg(test)]
pub(crate) fn take_work() -> (usize, usize) {
    WORK.with(|work| work.replace((0, 0)))
}

/// Facts tied to this parsed module; absence never means an arbitrary call is safe.
#[derive(Default)]
pub(crate) struct MockEffects {
    pub resets: HashMap<NodeId, (MockReset, Option<SymbolId>)>,
    pub synchronous: HashSet<NodeId>,
    pub declarations: HashSet<NodeId>,
    pub persistent_uses: HashMap<NodeId, SymbolId>,
}

#[derive(Clone, Copy)]
enum Boundary {
    Module,
    Function(NodeId),
    Unknown,
}

struct Runtime {
    callbacks: HashSet<NodeId>,
    boundaries: HashMap<NodeId, Boundary>,
}

impl Runtime {
    /// Parent IDs precede children: each lexical boundary is visited once, including class fields.
    fn of(tree: &Tree, callbacks: &[NodeId]) -> Self {
        let mut boundaries = HashMap::new();
        for node in tree.nodes() {
            #[cfg(test)]
            WORK.with(|work| {
                let (reads, nodes) = work.get();
                work.set((reads, nodes + 1));
            });
            let boundary = match tree.parent(node) {
                None => Boundary::Module,
                Some(parent) if tree.is_function(parent) => Boundary::Function(parent),
                Some(parent) if tree.kind(parent) == "ClassBody" => Boundary::Unknown,
                Some(parent) => *boundaries.get(&parent).unwrap_or(&Boundary::Unknown),
            };
            boundaries.insert(node, boundary);
        }
        Self {
            callbacks: callbacks.iter().copied().collect(),
            boundaries,
        }
    }

    /// Runtime uses must belong to recorded callbacks, rather than arbitrary deferred functions.
    fn contains(&self, node: NodeId) -> bool {
        self.callback(node).is_some()
    }

    /// Resolve the already recorded runtime owner without walking ancestors again.
    fn callback(&self, node: NodeId) -> Option<NodeId> {
        match self.boundaries.get(&node) {
            Some(Boundary::Function(callback)) if self.callbacks.contains(callback) => {
                Some(*callback)
            }
            _ => None,
        }
    }

    /// Module-level allocation has a separate closed-position proof; deferred uses need a callback.
    fn bounded(&self, node: NodeId) -> bool {
        matches!(self.boundaries.get(&node), Some(Boundary::Module)) || self.contains(node)
    }
}

impl MockEffects {
    /// A tracked instance reset returns its callable receiver; registry resets do not.
    pub(crate) fn reset_returns_callable(&self, call: NodeId) -> bool {
        self.resets
            .get(&call)
            .is_some_and(|(_, target)| target.is_some())
    }

    /// Read local namespace facts without resolving or loading dependencies.
    pub(crate) fn read(input: crate::inventory::Input<'_>, callbacks: &[NodeId]) -> Self {
        #[cfg(test)]
        WORK.with(|work| {
            let (reads, nodes) = work.get();
            work.set((reads + 1, nodes));
        });
        let mut module = Module::new(&input);
        module.initialize_bindings();
        if !module.framework_mocking_uses_are_tracked() || module.has_untracked_loads() {
            return Self::default();
        }
        let mut facts = Self::default();
        let runtime = Runtime::of(module.tree, callbacks);
        for call in module
            .tree
            .nodes()
            .filter(|&node| module.tree.kind(node) == "CallExpression")
        {
            if facts.namespace_call(&module, call, &runtime).is_none() {
                return Self::default();
            }
        }
        facts.record_factories(&module, &runtime);
        facts
    }

    /// A recorded global reset has stable receiver identity, empty operands and known activation.
    fn namespace_call(
        &mut self,
        module: &Module<'_>,
        call: NodeId,
        runtime: &Runtime,
    ) -> Option<()> {
        let tree = module.tree;
        let Some(member) = tree.child(call, "callee").map(|node| tree.inner(node)) else {
            return Some(());
        };
        let Some(receiver) = tree.child(member, "object") else {
            return Some(());
        };
        if !module.mocking_namespace(receiver) {
            return Some(());
        }
        runtime.bounded(call).then_some(())?;
        if !tree.list(call, "arguments").is_empty() || tree.flag(call, "optional") {
            return Some(());
        }
        if let Some(MockOperation::GlobalReset(reset)) = module
            .setting
            .dialect
            .mock_operation(member_name(tree, member))
        {
            self.resets.insert(call, (reset, None));
            self.synchronous.extend([member, call]);
        }
        Some(())
    }

    /// Invocation-specific API promotions participate in the cache identity.
    pub(crate) fn runtime_callbacks(parsed: &Parsed, found: &Inventory) -> Vec<NodeId> {
        let tree = &parsed.tree;
        let mut runtime: Vec<_> = found
            .sites
            .iter()
            .filter(|site| {
                matches!(
                    site.kind,
                    SiteKind::Registers(Registers::Test | Registers::Hook(_))
                )
            })
            .flat_map(|site| tree.list(site.node, "arguments"))
            .flatten()
            .map(|node| tree.inner(node))
            .filter(|&node| tree.is_function(node))
            .collect();
        runtime.sort_unstable();
        runtime.dedup();
        runtime
    }

    /// Conservative retained table storage; hash bucket and control bytes are included.
    pub(crate) fn retained_bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + self.resets.capacity()
                * (std::mem::size_of::<(NodeId, (MockReset, Option<SymbolId>))>() + 1)
                * 2
            + self.synchronous.capacity() * (std::mem::size_of::<NodeId>() + 1) * 2
            + self.declarations.capacity() * (std::mem::size_of::<NodeId>() + 1) * 2
            + self.persistent_uses.capacity() * (std::mem::size_of::<(NodeId, SymbolId)>() + 1) * 2
    }
}
