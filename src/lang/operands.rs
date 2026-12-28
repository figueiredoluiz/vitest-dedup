//! Source-local operand construction and completion over the owned syntax and binding facts.

use super::{proof, Declaration, Field, NodeId, Parsed, SymbolId};
use serde_json::Value;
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
    /// The expression, data or shared source-work allowance was exhausted.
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
    statements: HashMap<NodeId, bool>,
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
            statements: HashMap::new(),
        }
    }

    /// The immutable source whose node and binding identities this proof uses.
    pub(crate) fn parsed(&self) -> &'a Parsed {
        self.parsed
    }

    /// Strip only the owned tree's transparent wrappers, charging the shared source allowance.
    pub(crate) fn inner(&mut self, node: NodeId) -> Option<NodeId> {
        if self.limited {
            return None;
        }
        let inner = self.parsed.tree.inner_budgeted(node, &mut self.left);
        self.limited |= inner.is_none();
        inner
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

    /// Prove primitive scalar data and dense inline arrays without constructing their values.
    /// Const initializers stay scalar: immutable bindings do not prove an aliased array unwritten.
    /// Every string occurrence shares the existing text bound, including cached const reads.
    pub(crate) fn primitive_data(&mut self, node: NodeId, left: &mut usize) -> OperandCompletion {
        use OperandCompletion::{Limit, Proved, Unknown};
        if !self.spend(1) {
            return Limit;
        }
        let parsed = self.parsed;
        if parsed.parse_errors != 0 || !parsed.module_syntax_proved {
            return Unknown;
        }
        let tree = &parsed.tree;
        let mut pending = vec![(node, true)];
        let mut text_left = super::limits::MAX_TEXT_BYTES;
        while let Some((node, arrays)) = pending.pop() {
            if !self.spend(1) || *left == 0 {
                return Limit;
            }
            *left -= 1;
            let Some(node) = self.inner(node) else {
                return Limit;
            };
            match tree.kind(node) {
                "Literal" => match tree.field_of(node, "value") {
                    Field::Value(Value::String(text)) => {
                        let Some(remaining) = text_left.checked_sub(text.len()) else {
                            return Limit;
                        };
                        text_left = remaining;
                    }
                    Field::Value(Value::Bool(_) | Value::Number(_)) => {}
                    Field::Value(Value::Null) if tree.text(node, "raw") == Some("null") => {}
                    _ => return Unknown,
                },
                "ArrayExpression" if arrays => {
                    let mut items = tree.list_entries(node, "elements");
                    // Bound pending work, then charge each slot before inspecting it.
                    if items.len() > left.saturating_sub(pending.len()) {
                        return Limit;
                    }
                    for _ in 0..items.len() {
                        if !self.spend(1) {
                            return Limit;
                        }
                        let Some(item) = items.next().flatten() else {
                            return Unknown;
                        };
                        pending.push((item, true));
                    }
                }
                "Identifier" => {
                    let Some(symbol) = parsed.scopes.symbol_at(tree.span(node).start) else {
                        return Unknown;
                    };
                    let Declaration::Variable(declaration) =
                        parsed.scopes.symbol(symbol).declaration
                    else {
                        return Unknown;
                    };
                    if tree
                        .parent(declaration)
                        .and_then(|parent| tree.text(parent, "kind"))
                        != Some("const")
                        || tree.span(declaration).end >= tree.span(node).start
                        || tree
                            .child(declaration, "id")
                            .is_none_or(|id| tree.kind(id) != "Identifier")
                    {
                        return Unknown;
                    }
                    if !self.immutable(symbol) || !self.read_completes(node, Some(declaration)) {
                        return if self.limited { Limit } else { Unknown };
                    }
                    let Some(init) = tree.child(declaration, "init") else {
                        return Unknown;
                    };
                    pending.push((init, false));
                }
                _ => return Unknown,
            }
        }
        Proved
    }

    /// Keep the logical expression allowance at every visit, including cached binding reads.
    pub(crate) fn value(&mut self, node: NodeId, left: &mut usize) -> OperandCompletion {
        self.check(node, left, true)
    }

    /// Preserve the existing construction policy and its work charges without proving reads.
    pub(crate) fn construction(&mut self, node: NodeId, left: &mut usize) -> bool {
        self.check(node, left, false).inert()
    }

    /// Prove local predecessors after entry to `root`, without predicting any call's effects.
    /// Static module links execute before that entry; their admission belongs to the caller.
    pub(crate) fn predecessors_complete(&mut self, site: NodeId, root: NodeId) -> bool {
        self.relative_statements_complete(site, root, true)
    }

    /// Prove continuation from a reached registration to the end of one repeated body.
    pub(crate) fn successors_complete(&mut self, site: NodeId, root: NodeId) -> bool {
        self.relative_statements_complete(site, root, false)
    }

    /// Both local directions compose the same statement facts and charge the same source work.
    fn relative_statements_complete(&mut self, site: NodeId, root: NodeId, before: bool) -> bool {
        if site == root {
            return true;
        }
        let tree = &self.parsed.tree;
        let mut child = site;
        for parent in tree.ancestors(site) {
            if !self.spend(1) {
                return false;
            }
            if matches!(tree.kind(parent), "Program" | "BlockStatement") {
                let mut found = false;
                for statement in tree.list_entries(parent, "body") {
                    if !self.spend(1) {
                        return false;
                    }
                    let Some(statement) = statement else {
                        return false;
                    };
                    if statement == child {
                        found = true;
                        if before {
                            break;
                        }
                        continue;
                    }
                    if (before || found) && !self.statement_completes(statement) {
                        return false;
                    }
                }
                if !found {
                    return false;
                }
            } else {
                let transparent = match tree.kind(parent) {
                    "ExpressionStatement" | "ParenthesizedExpression" => true,
                    kind if kind.starts_with("TS") && tree.wrapped_expression(parent).is_some() => {
                        true
                    }
                    "CallExpression" => tree.is_function(tree.inner(child)),
                    "ForStatement" | "ForInStatement" | "ForOfStatement" | "WhileStatement"
                    | "DoWhileStatement" | "LabeledStatement" => {
                        tree.child(parent, "body") == Some(child)
                    }
                    _ if tree.is_function(parent) => tree.child(parent, "body") == Some(child),
                    _ => false,
                };
                if !transparent {
                    // Entry to an embedded registration proves neither the containing
                    // expression's other operands nor a control statement's remainder.
                    return false;
                }
            }
            if parent == root {
                return true;
            }
            child = parent;
        }
        false
    }

    /// Compose strict operand facts for straight-line declarations and expression statements.
    /// Other statements reuse the existing bounded inert-completion proof.
    fn statement_completes(&mut self, statement: NodeId) -> bool {
        if !self.spend(1) {
            return false;
        }
        if let Some(&known) = self.statements.get(&statement) {
            return known;
        }
        let tree = &self.parsed.tree;
        let known = if tree.erased_declaration(statement) {
            true
        } else {
            match tree.kind(statement) {
                "ImportDeclaration"
                | "ExportAllDeclaration"
                | "FunctionDeclaration"
                | "EmptyStatement" => true,
                "ExportNamedDeclaration" => tree
                    .child(statement, "declaration")
                    .is_none_or(|declaration| self.statement_completes(declaration)),
                "VariableDeclaration"
                    if matches!(tree.text(statement, "kind"), Some("var" | "let" | "const")) =>
                {
                    tree.list_entries(statement, "declarations")
                        .all(|declaration| {
                            self.spend(1)
                                && declaration.is_some_and(|declaration| {
                                    tree.child(declaration, "id")
                                        .is_some_and(|id| tree.kind(id) == "Identifier")
                                        && tree.child(declaration, "init").is_none_or(|init| {
                                            self.value(init, &mut 4096) == OperandCompletion::Proved
                                        })
                                })
                        })
                }
                "ExpressionStatement" => {
                    tree.child(statement, "expression")
                        .is_some_and(|expression| {
                            self.value(expression, &mut 4096) == OperandCompletion::Proved
                        })
                }
                _ => {
                    let mut nodes = 1usize;
                    for _ in tree.descendants(statement) {
                        if !self.spend(1) {
                            return false;
                        }
                        nodes += 1;
                    }
                    // The shared completion proof bounds nesting at 64; charge its subtree
                    // visits, completion sets and source-wide initialization walks up front.
                    let work = nodes.saturating_mul(
                        nodes
                            .saturating_mul(65)
                            .saturating_add(tree.nodes().count().saturating_mul(4)),
                    );
                    self.spend(work)
                        && super::completes_inertly(tree, &self.parsed.scopes, statement)
                }
            }
        };
        self.statements.insert(statement, known);
        known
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
        if !self.spend(1) {
            return Limit;
        }
        if *left == 0 {
            // Strict completion refuses only this expression. Keep the legacy construction
            // policy, whose callers historically stop their source scan on a logical limit.
            self.limited |= !completion;
            return Limit;
        }
        *left -= 1;
        let parsed = self.parsed;
        let tree = &parsed.tree;
        let node = if completion {
            let Some(inner) = self.inner(node) else {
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
            "ArrayExpression" | "ObjectExpression" => self.collection(node, left, completion),
            _ => Unknown,
        }
    }

    /// Prove each materialized operand with the same allowance as its collection.
    fn collection(
        &mut self,
        node: NodeId,
        left: &mut usize,
        completion: bool,
    ) -> OperandCompletion {
        use OperandCompletion::{Limit, Proved, Unknown};
        let tree = &self.parsed.tree;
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
                // Construction pays for each reached array hole without spending a logical node.
                if !completion && !object && !self.spend(1) {
                    return Limit;
                }
                continue;
            };
            if object {
                let Some(value) = self.object_operand(child) else {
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

    /// Read a non-computed data property whose initializer cannot change the prototype.
    fn object_operand(&self, node: NodeId) -> Option<NodeId> {
        let tree = &self.parsed.tree;
        if tree.kind(node) != "Property"
            || tree.flag(node, "computed")
            || tree.text(node, "kind") != Some("init")
            || super::property_name(tree, node) == Some("__proto__")
        {
            return None;
        }
        tree.child(node, "value")
    }
}

#[cfg(test)]
mod tests;
