//! Parameter bindings and work limits for owned runner callables.

use super::{Parameter, ParameterBinding, Refusal};
use crate::lang::{self, proof, NodeId, Parsed, SymbolId};
use crate::memory::HeapBytes;
use std::collections::HashSet;

impl HeapBytes for Parameter {
    /// Include the owned binding vector and the paths its entries retain.
    fn heap_bytes(&self) -> usize {
        let Self { bindings } = self;
        bindings.heap_bytes()
    }
}

impl HeapBytes for ParameterBinding {
    /// Only the property path owns storage beyond the binding itself.
    fn heap_bytes(&self) -> usize {
        let Self {
            symbol: _,
            path,
            default: _,
        } = self;
        path.heap_bytes()
    }
}

/// A parameter is [`proof::Immutable`]; destructuring may repeat its one binding span.
fn immutable_parameter(
    parsed: &Parsed,
    symbol: SymbolId,
    declarations: &proof::Declarations,
) -> Result<(), Refusal> {
    proof::immutable(&parsed.scopes, symbol, declarations.get(symbol))
        .map(drop)
        .ok_or(Refusal::Parameters)
}

/// Only synchronous functions with plain, immutable positional parameters have binding templates.
pub(super) fn parameters(
    parsed: &Parsed,
    function: NodeId,
    direct_eval: bool,
) -> Result<Vec<Parameter>, Refusal> {
    let parameters = returned_parameters(parsed, function, direct_eval)?;
    if parameters.iter().any(|parameter| {
        !matches!(
            parameter.bindings.as_slice(),
            [ParameterBinding { path, default: None, .. }] if path.is_empty()
        )
    }) {
        return Err(Refusal::Parameters);
    }
    Ok(parameters)
}

/// The shared per-function allowance for parameter proofs and owned path copies.
const MAX_PARAMETER_WORK: usize = 8 * 1024 * 1024;

/// Synchronous returned factories and leaves may destructure static object data.
pub(crate) fn returned_parameters(
    parsed: &Parsed,
    function: NodeId,
    direct_eval: bool,
) -> Result<Vec<Parameter>, Refusal> {
    if direct_eval {
        return Err(Refusal::Parameters);
    }
    let tree = &parsed.tree;
    let params = tree.list(function, "params");
    if !synchronous_callable(parsed, function) {
        return Err(Refusal::Callable);
    }
    if params.is_empty() {
        return Ok(Vec::new());
    }
    let nodes = tree.nodes().count();
    if params.len().saturating_mul(nodes) > MAX_PARAMETER_WORK {
        return Err(Refusal::Limit);
    }
    let mut proof = ParameterProof {
        parsed,
        nodes,
        declarations: proof::Declarations::of(tree, &parsed.scopes),
        remaining: MAX_PARAMETER_WORK,
    };
    let parameters: Vec<_> = params
        .into_iter()
        .map(|parameter| proof.parameter(parameter))
        .collect::<Result<_, _>>()?;
    let bindings = parameters
        .iter()
        .map(|parameter| parameter.bindings.len())
        .sum::<usize>();
    if bindings.saturating_mul(nodes) > MAX_PARAMETER_WORK {
        return Err(Refusal::Limit);
    }
    Ok(parameters)
}

/// The reader can replay only synchronous, receiver-independent bodies.
fn synchronous_callable(parsed: &Parsed, function: NodeId) -> bool {
    let tree = &parsed.tree;
    !tree.flag(function, "async")
        && !tree.flag(function, "generator")
        && tree
            .child(function, "body")
            .is_some_and(|body| !lang::uses_receiver(tree, &parsed.scopes, body))
}

/// Per-parameter path and flattened bindings, with no ownership shared across arguments.
#[derive(Default)]
struct Bindings {
    path: Vec<String>,
    entries: Vec<ParameterBinding>,
}

/// The declarations snapshot and work allowance shared by every binding in the callable.
struct ParameterProof<'a> {
    parsed: &'a Parsed,
    nodes: usize,
    declarations: proof::Declarations,
    remaining: usize,
}

impl ParameterProof<'_> {
    /// Flattens one positional parameter and requires at least one supported binding.
    fn parameter(&mut self, pattern: Option<NodeId>) -> Result<Parameter, Refusal> {
        let pattern = pattern.ok_or(Refusal::Parameters)?;
        let mut bindings = Bindings::default();
        self.pattern(pattern, &mut bindings)?;
        if bindings.entries.is_empty() {
            return Err(Refusal::Parameters);
        }
        Ok(Parameter {
            bindings: bindings.entries,
        })
    }

    /// Selects a binding route from the recorded pattern kind.
    fn pattern(&mut self, pattern: NodeId, bindings: &mut Bindings) -> Result<(), Refusal> {
        match self.parsed.tree.kind(pattern) {
            "Identifier" => self.identifier(pattern, bindings),
            "AssignmentPattern" => self.default_binding(pattern, bindings),
            "ObjectPattern" => self.object(pattern, bindings),
            _ => Err(Refusal::Parameters),
        }
    }

    /// Pays for a binding and its copied path before resolving and owning them.
    fn identifier(&mut self, pattern: NodeId, bindings: &mut Bindings) -> Result<(), Refusal> {
        let path = &bindings.path;
        let cost = path.iter().fold(
            self.nodes
                .saturating_add(std::mem::size_of::<ParameterBinding>())
                .saturating_add(path.len().saturating_mul(std::mem::size_of::<String>())),
            |cost, key| cost.saturating_add(key.len()),
        );
        self.remaining = self.remaining.checked_sub(cost).ok_or(Refusal::Limit)?;
        let symbol = self
            .parsed
            .scopes
            .symbol_at(self.parsed.tree.span(pattern).start)
            .ok_or(Refusal::Parameters)?;
        immutable_parameter(self.parsed, symbol, &self.declarations)?;
        bindings.entries.push(ParameterBinding {
            symbol,
            path: path.clone(),
            default: None,
        });
        Ok(())
    }

    /// A default may attach to exactly one plain identifier selection.
    fn default_binding(&mut self, pattern: NodeId, bindings: &mut Bindings) -> Result<(), Refusal> {
        let tree = &self.parsed.tree;
        let left = tree.child(pattern, "left").ok_or(Refusal::Parameters)?;
        if tree.kind(left) != "Identifier" {
            return Err(Refusal::Parameters);
        }
        let before = bindings.entries.len();
        self.pattern(left, bindings)?;
        if bindings.entries.len() != before + 1 {
            return Err(Refusal::Parameters);
        }
        bindings.entries[before].default = tree.child(pattern, "right");
        Ok(())
    }

    /// Statically named object properties must be unique and bind in source order.
    fn object(&mut self, pattern: NodeId, bindings: &mut Bindings) -> Result<(), Refusal> {
        let tree = &self.parsed.tree;
        let properties = tree.list(pattern, "properties");
        if properties.is_empty() {
            return Err(Refusal::Parameters);
        }
        let mut names = HashSet::new();
        for property in properties.into_iter().flatten() {
            let name = static_property(tree, property).ok_or(Refusal::Parameters)?;
            if name == "__proto__" || !names.insert(name) {
                return Err(Refusal::Parameters);
            }
            bindings.path.push(name.to_owned());
            self.pattern(
                tree.child(property, "value").ok_or(Refusal::Parameters)?,
                bindings,
            )?;
            bindings.path.pop();
        }
        Ok(())
    }
}

/// A parameter path may select only a statically named ordinary property.
fn static_property(tree: &lang::Tree, property: NodeId) -> Option<&str> {
    if tree.kind(property) != "Property"
        || tree.flag(property, "computed")
        || tree.text(property, "kind") != Some("init")
    {
        return None;
    }
    lang::property_name(tree, property)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The permanent large pattern stops before owning every amplified path, even before final checks.
    #[test]
    fn returned_parameter_paths_stop_before_allocation_limit() {
        let source = include_str!("../../../fixtures/oracle/factory-parameter-work/factory.ts");
        let parsed = lang::parse(std::path::Path::new("factory.ts"), source).unwrap();
        let tree = &parsed.tree;
        let function = tree
            .nodes()
            .find(|&node| {
                tree.kind(node) == "FunctionDeclaration"
                    && tree
                        .child(node, "id")
                        .is_some_and(|id| tree.text(id, "name") == Some("makeLarge"))
            })
            .unwrap();
        let pattern = tree.list(function, "params")[0].unwrap();
        let mut proof = ParameterProof {
            parsed: &parsed,
            nodes: tree.nodes().count(),
            declarations: proof::Declarations::of(tree, &parsed.scopes),
            remaining: MAX_PARAMETER_WORK,
        };
        let mut bindings = Bindings::default();
        let result = proof.pattern(pattern, &mut bindings);
        assert!(matches!(result, Err(Refusal::Limit)));
        assert!(!bindings.entries.is_empty() && bindings.entries.len() < 600);
    }
}
