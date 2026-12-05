//! Source-local operand construction and completion over the owned syntax and binding facts.

use super::{proof, Declaration, Field, NodeId, Parsed, SymbolId};
use std::collections::HashMap;

/// What the bounded construction proof establishes about evaluating one expression.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OperandCompletion {
    /// Evaluation completes without invoking user code or reading an unproved binding.
    Proved,
    /// Construction is inert, but reads, recovered syntax or unchecked literals remain unproved.
    Inert,
    /// The expression is outside the supported construction proof.
    Unknown,
    /// The logical-expression or source-work allowance was exhausted.
    Limit,
}

impl OperandCompletion {
    /// The legacy construction policy, without claiming every binding read completes.
    pub(crate) fn inert(self) -> bool {
        matches!(self, Self::Proved | Self::Inert)
    }

    /// Compose supported children without losing an uncertain read or refusal.
    fn and(self, other: Self) -> Self {
        match (self, other) {
            (Self::Limit, _) | (_, Self::Limit) => Self::Limit,
            (Self::Unknown, _) | (_, Self::Unknown) => Self::Unknown,
            (Self::Inert, _) | (_, Self::Inert) => Self::Inert,
            _ => Self::Proved,
        }
    }
}

/// Reuse static binding and per-read facts within one source-local operand proof.
pub(crate) struct OperandProof<'a> {
    parsed: &'a Parsed,
    left: usize,
    limited: bool,
    symbols: HashMap<SymbolId, bool>,
    unwritten: HashMap<SymbolId, bool>,
    reads: HashMap<NodeId, bool>,
    declarations: Option<proof::Declarations>,
}

impl<'a> OperandProof<'a> {
    /// Begin with an independent allowance for scans, reference checks and cached lookups.
    pub(crate) fn new(parsed: &'a Parsed, budget: usize) -> Self {
        Self {
            parsed,
            left: budget,
            limited: false,
            symbols: HashMap::new(),
            unwritten: HashMap::new(),
            reads: HashMap::new(),
            declarations: None,
        }
    }

    /// The immutable source whose node and binding identities this proof uses.
    pub(crate) fn parsed(&self) -> &'a Parsed {
        self.parsed
    }

    /// Remaining work, for a caller that shares its allowance with adjacent proofs.
    pub(crate) fn remaining(&self) -> usize {
        self.left
    }

    /// Whether any requested proof work exceeded the allowance.
    pub(crate) fn limited(&self) -> bool {
        self.limited
    }

    /// Charge before doing proof work; exhausted work never establishes a fact.
    pub(crate) fn spend(&mut self, work: usize) -> bool {
        if self.limited {
            return false;
        }
        match self.left.checked_sub(work) {
            Some(left) => {
                self.left = left;
                true
            }
            None => {
                self.limited = true;
                false
            }
        }
    }

    /// Retain the write-first barrier and index runtime declarations once.
    pub(crate) fn immutable(&mut self, symbol: SymbolId) -> bool {
        if !self.spend(1) {
            return false;
        }
        if let Some(&stable) = self.symbols.get(&symbol) {
            return stable;
        }
        if !self.unwritten(symbol) {
            if !self.limited {
                self.symbols.insert(symbol, false);
            }
            return false;
        }
        if self.declarations.is_none() {
            if !self.spend(self.parsed.tree.nodes().count().saturating_mul(2)) {
                return false;
            }
            self.declarations = Some(proof::Declarations::of(
                &self.parsed.tree,
                &self.parsed.scopes,
            ));
        }
        let declared = self
            .declarations
            .as_ref()
            .map(|declarations| declarations.get(symbol))
            .unwrap_or_default();
        let stable = declared.occurrences == 1
            && proof::immutable(&self.parsed.scopes, symbol, declared).is_some();
        self.symbols.insert(symbol, stable);
        stable
    }

    /// Recorded writes belong to the immutable source, independently of value evaluation.
    pub(crate) fn unwritten(&mut self, symbol: SymbolId) -> bool {
        if !self.spend(1) {
            return false;
        }
        if let Some(&stable) = self.unwritten.get(&symbol) {
            return stable;
        }
        if !self.spend(self.parsed.scopes.symbol(symbol).references.len()) {
            return false;
        }
        let stable = proof::unwritten(&self.parsed.scopes, symbol).is_some();
        self.unwritten.insert(symbol, stable);
        stable
    }

    /// Reuse initialization at the exact read, charging both ancestor walks before the proof.
    fn read_completes(&mut self, read: NodeId, declarator: Option<NodeId>) -> bool {
        if !self.spend(1) {
            return false;
        }
        if let Some(&known) = self.reads.get(&read) {
            return known;
        }
        let parsed = self.parsed;
        let mut known = !parsed.scopes.reads_global_eval();
        for ancestor in parsed.tree.ancestors(read) {
            if !self.spend(2) {
                return false;
            }
            known &= parsed.tree.kind(ancestor) != "WithStatement"
                && !parsed.tree.flag(ancestor, "declare");
        }
        let known = known
            && declarator.is_none_or(|declaration| {
                parsed
                    .tree
                    .parent(declaration)
                    .is_some_and(|parent| !parsed.tree.erased_declaration(parent))
                    && proof::initialized(&parsed.tree, declaration, read).is_some()
            });
        self.reads.insert(read, known);
        known
    }

    /// Keep the logical expression allowance at every visit, including cached binding reads.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "Completion consumers land separately from the construction refactor"
        )
    )]
    pub(crate) fn value(&mut self, node: NodeId, left: &mut usize) -> OperandCompletion {
        self.check(node, left, true)
    }

    /// Preserve the existing construction policy and its work charges without proving reads.
    pub(crate) fn construction(&mut self, node: NodeId, left: &mut usize) -> bool {
        self.check(node, left, false).inert()
    }

    /// Limits and unproved source syntax cannot establish completed evaluation.
    fn check(&mut self, node: NodeId, left: &mut usize, completion: bool) -> OperandCompletion {
        let result = self.evaluate(node, left, completion);
        if self.limited {
            OperandCompletion::Limit
        } else if result == OperandCompletion::Proved
            && (self.parsed.parse_errors != 0 || completion && !self.parsed.module_syntax_proved)
        {
            OperandCompletion::Inert
        } else {
            result
        }
    }

    /// Compose construction and read facts in the same owned-AST traversal.
    fn evaluate(&mut self, node: NodeId, left: &mut usize, completion: bool) -> OperandCompletion {
        use OperandCompletion::{Inert, Limit, Proved, Unknown};
        if !self.spend(1) || *left == 0 {
            self.limited = true;
            return Limit;
        }
        *left -= 1;
        let parsed = self.parsed;
        let tree = &parsed.tree;
        let node = if completion {
            let Some(inner) = tree.inner_budgeted(node, &mut self.left) else {
                self.limited = true;
                return Limit;
            };
            inner
        } else {
            tree.inner(node)
        };
        match tree.kind(node) {
            "Literal" | "FunctionExpression" | "ArrowFunctionExpression" => Proved,
            "Identifier" => {
                let Some(symbol) = parsed.scopes.symbol_at(tree.span(node).start) else {
                    return Unknown;
                };
                if !self.immutable(symbol) {
                    return Unknown;
                }
                match parsed.scopes.symbol(symbol).declaration {
                    Declaration::Function(_) => {
                        if completion && self.read_completes(node, None) {
                            Proved
                        } else {
                            Inert
                        }
                    }
                    Declaration::Import {
                        import, specifier, ..
                    } if tree.text(import, "importKind") != Some("type")
                        && tree.text(specifier, "importKind") != Some("type") =>
                    {
                        Inert
                    }
                    Declaration::Variable(declaration)
                        if tree
                            .parent(declaration)
                            .and_then(|parent| tree.text(parent, "kind"))
                            == Some("const")
                            && tree.span(declaration).end < tree.span(node).start =>
                    {
                        let Some(init) = tree.child(declaration, "init") else {
                            return Unknown;
                        };
                        let value = self.check(init, left, completion);
                        if !value.inert() {
                            return value;
                        }
                        value.and(
                            if completion && self.read_completes(node, Some(declaration)) {
                                Proved
                            } else {
                                Inert
                            },
                        )
                    }
                    _ => Unknown,
                }
            }
            "ArrayExpression" | "ObjectExpression" => {
                let object = tree.kind(node) == "ObjectExpression";
                let Field::List(items) =
                    tree.field_of(node, if object { "properties" } else { "elements" })
                else {
                    return Unknown;
                };
                if completion && !self.spend(items.len()) {
                    return Limit;
                }
                let mut result = Proved;
                for item in items {
                    let Field::Node(mut child) = *item else {
                        continue;
                    };
                    if object {
                        if tree.kind(child) != "Property"
                            || tree.flag(child, "computed")
                            || tree.text(child, "kind") != Some("init")
                            || super::property_name(tree, child) == Some("__proto__")
                        {
                            return Unknown;
                        }
                        let Some(value) = tree.child(child, "value") else {
                            return Unknown;
                        };
                        child = value;
                    }
                    result = result.and(self.check(child, left, completion));
                    if !result.inert() {
                        return result;
                    }
                }
                result
            }
            _ => Unknown,
        }
    }
}

#[cfg(test)]
mod tests;
