//! Invocation facts shared by the planner and corpus readers.

use super::*;

/// One already bound template; its node and symbol IDs belong only to its own parsed module.
#[derive(Clone)]
pub(in crate::corpus) struct Frame {
    /// The caller consumes only diagnostic hook records from this read of the template.
    pub diagnostic_only: bool,
    /// Derived registrations proved throughout this caller batch, used only for mutation facts.
    pub mutation_sites: HashSet<(u32, u32)>,
    /// Complete module inventory checked by the planner before normalization.
    pub inventory: Option<Box<Inventory>>,
    pub function: NodeId,
    pub bindings: InvocationBindings,
    pub values: HashMap<SymbolId, Value>,
    pub sites: HashSet<NodeId>,
    /// In the calling file's own module, its top-level registrations: a read of that module for a
    /// same-file helper's tests treats them as the caller's read does, not as module setup.
    pub registrations: HashSet<NodeId>,
    /// Proved inert caller statements shared only with a read of the same parsed tree.
    pub inert_statements: Option<Rc<HashSet<NodeId>>>,
    /// Returned-closure wrapper sites proved to be tests, with their derived modifier chain.
    pub derived: DerivedModifiers,
}

impl Frame {
    /// Every invocation consumer sees the same caller-batch and per-call derived sites.
    pub(in crate::corpus) fn promote_inventory(&self, parsed: &Parsed, found: &mut Inventory) {
        if self.mutation_sites.is_empty() && self.derived.is_empty() {
            return;
        }
        promote_sites(found, |node| {
            let span = parsed.tree.span(node);
            self.derived.contains_key(&node)
                || self.mutation_sites.contains(&(span.start, span.end))
        });
    }
}

/// Apply recorded site proofs to a private inventory before any structural consumer reads it.
fn promote_sites(found: &mut Inventory, proved: impl Fn(NodeId) -> bool) {
    for site in &mut found.sites {
        if proved(site.node) {
            site.kind = SiteKind::Registers(Registers::Test);
            site.provenance = inventory::Provenance::Derived;
            site.chain.clear();
        }
    }
}

/// One fully read call; a failure discards the complete file's proposed expansion batch.
pub(in crate::corpus) struct Expansion {
    pub scheduling_safe: bool,
    pub call: NodeId,
    pub tests: Vec<TestCase>,
    pub sources: Vec<(PathBuf, String)>,
    /// Hooks registered by this proved invocation, attached to its caller scope.
    pub hooks: Vec<ImportedHook>,
    pub diagnostic_hooks: Vec<(PathBuf, crate::corpus::records::DiagnosticHook)>,
}

/// A hook written in a runner and registered at one caller invocation.
#[derive(Clone)]
pub(in crate::corpus) struct ImportedHook {
    pub call: NodeId,
    pub hook: Hook,
}

/// The registrations one invocation contributes before the caller assigns their scope.
pub(super) struct Invocation {
    pub scheduling_safe: bool,
    pub tests: Vec<TestCase>,
    pub hooks: Vec<Hook>,
    pub diagnostic_hooks: Vec<(PathBuf, crate::corpus::records::DiagnosticHook)>,
}

/// Complete expansions, or the caller scopes whose effects remain unproved.
#[derive(Default)]
pub(in crate::corpus) struct Batch {
    /// A proved caller lifecycle, shared by all tests registered in this module.
    pub caller_context: Option<String>,
    pub calls: Vec<Expansion>,
    pub refused: HashSet<Option<NodeId>>,
    /// Sites written inside a same-file helper: they register only through the admitted calls,
    /// which carry their cases, so the file does not read them again.
    pub templates: HashSet<NodeId>,
    /// Proved callback sites belonging to the caller's own parsed module.
    pub mutation_sites: HashSet<(u32, u32)>,
    /// Statements proved inert by a completed expansion of this file.
    pub inert_statements: Option<Rc<HashSet<NodeId>>>,
}

impl Batch {
    /// Carry a completed caller's mutation proofs into handwritten-test normalization.
    pub(in crate::corpus) fn promote_inventory(&self, parsed: &Parsed, found: &mut Inventory) {
        if self.mutation_sites.is_empty() {
            return;
        }
        promote_sites(found, |node| {
            let span = parsed.tree.span(node);
            self.mutation_sites.contains(&(span.start, span.end))
        });
    }
}

/// Titles read the invocation's symbol bindings, never same-spelled names in another scope.
pub(in crate::corpus) fn title(
    parsed: &Parsed,
    call: NodeId,
    frame: Option<&Frame>,
) -> Option<String> {
    match frame {
        Some(frame) => normal::titles::title_with_bindings(parsed, call, &frame.values),
        None => normal::titles::title(parsed, call),
    }
}

/// Invocation bindings and deferred reads visible to a title in an enclosing suite row.
pub(in crate::corpus) struct SuiteTitle<'a, 'scope> {
    pub frame: Option<&'a Frame>,
    pub bindings: &'a HashMap<SymbolId, crate::lang::Scalar>,
    pub deferral: &'a normal::titles::Deferral<'scope>,
}

/// [`title`] with suite row bindings and the values their enclosing scope leaves.
pub(in crate::corpus) fn title_in_suite(
    parsed: &Parsed,
    call: NodeId,
    context: SuiteTitle<'_, '_>,
) -> Option<String> {
    use crate::lang::Scalar;
    let mut values = context
        .frame
        .map(|frame| frame.values.clone())
        .unwrap_or_default();
    // A value JSON cannot hold remains unbound, so a title that reads it refuses.
    values.extend(context.bindings.iter().filter_map(|(&symbol, scalar)| {
        let value = match scalar {
            Scalar::Null => Value::Null,
            Scalar::Bool(value) => Value::Bool(*value),
            Scalar::Number(value) => Value::Number(serde_json::Number::from_f64(*value)?),
            Scalar::String(text) => Value::String(text.clone()),
            Scalar::Undefined | Scalar::BigInt(_) => return None,
        };
        Some((symbol, value))
    }));
    normal::titles::title_deferred(parsed, call, &values, Some(context.deferral))
}
