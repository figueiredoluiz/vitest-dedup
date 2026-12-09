//! How many times a collection-scope registration runs, as enclosing loops and iteration
//! callbacks decide it.
use super::Normalizer;
use crate::framework::{Chain, Dialect};
use crate::lang::operands::{OperandCompletion, OperandProof};
use crate::lang::{proof, Declaration, Field, NodeId, SymbolId, Tree};
use serde_json::Value;
use std::collections::HashMap;

#[cfg(test)]
thread_local! {
    /// Bodies [`jumps`] has scanned on this test thread.
    pub(crate) static JUMP_SCANS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Iterations above this make a population unknown rather than materialize its cases.
const MAX_ITERATIONS: u64 = 10_000;

/// How many times a registration runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Population {
    /// Exactly this many, zero included.
    Known(u32),
    /// An enclosing loop or callback whose count the analyzer cannot prove.
    Unknown,
}

impl Normalizer<'_> {
    /// Omitted weights require supported inputs and completed collection around each invocation.
    pub(crate) fn registration_operands_complete(
        &mut self,
        site: NodeId,
        proof: &mut OperandProof<'_>,
        completed: &mut HashMap<NodeId, bool>,
    ) -> bool {
        // Charge the preflight and shared scope walk before constructing its scope list.
        let tree = self.tree;
        if !proof.predecessors_complete(site, self.registration_root.unwrap_or(tree.root())) {
            return false;
        }
        let mut child = site;
        for ancestor in tree.ancestors(site) {
            if !proof.spend(2) {
                return false;
            }
            if Some(ancestor) == self.registration_root {
                break;
            }
            let iteration_callback =
                tree.is_function(ancestor) && self.registration_time_callback(ancestor);
            let repeated_body = (matches!(
                tree.kind(ancestor),
                "ForStatement"
                    | "ForInStatement"
                    | "ForOfStatement"
                    | "WhileStatement"
                    | "DoWhileStatement"
            ) && matches!(loop_part(tree, ancestor, child), LoopPart::Body))
                || (tree.is_function(ancestor)
                    && (iteration_callback || self.structure.suites.contains_key(&ancestor)));
            if repeated_body
                && tree
                    .child(ancestor, "body")
                    .is_none_or(|body| !proof.successors_complete(site, body))
            {
                return false;
            }
            if tree.kind(ancestor) == "ForOfStatement"
                && matches!(loop_part(tree, ancestor, child), LoopPart::Body)
            {
                if tree
                    .child(ancestor, "right")
                    .is_none_or(|right| proof.value(right, &mut 4096) != OperandCompletion::Proved)
                {
                    return false;
                }
            } else if iteration_callback {
                let Some(call) = tree.outer_parent(ancestor) else {
                    return false;
                };
                let receiver = tree
                    .child(call, "callee")
                    .and_then(|callee| proof.inner(callee))
                    .and_then(|callee| tree.child(callee, "object"));
                if receiver.is_none_or(|receiver| {
                    proof.value(receiver, &mut 4096) != OperandCompletion::Proved
                }) || tree.list_entries(call, "arguments").any(|argument| {
                    argument.is_none_or(|argument| {
                        proof.value(argument, &mut 4096) != OperandCompletion::Proved
                    })
                }) {
                    return false;
                }
            }
            child = ancestor;
        }
        let Some(scopes) = self.suites_around(site) else {
            return false;
        };
        std::iter::once(site)
            .chain(
                scopes
                    .iter()
                    .filter_map(|scope| self.structure.suites.get(scope).copied()),
            )
            .all(|call| {
                if !proof.spend(1) {
                    return false;
                }
                if let Some(&known) = completed.get(&call) {
                    return known;
                }
                let known = registration_inputs_complete(proof, call, self.setting.dialect);
                completed.insert(call, known);
                known
            })
    }

    /// The product of the iteration counts of every loop body and `.forEach`/`.map` callback
    /// between `site` and the registration root, around enclosing suites too.
    pub fn population(&mut self, site: NodeId) -> Population {
        let tree = self.tree;
        let mut total: u64 = 1;
        let mut child = site;
        for ancestor in tree.ancestors(site) {
            if Some(ancestor) == self.registration_root {
                break;
            }
            let count = match tree.kind(ancestor) {
                "ForStatement" | "ForInStatement" | "ForOfStatement" | "WhileStatement"
                | "DoWhileStatement" => match loop_part(tree, ancestor, child) {
                    LoopPart::Body => self.loop_count(ancestor, site),
                    LoopPart::Once => {
                        child = ancestor;
                        continue;
                    }
                    LoopPart::Repeated => None,
                },
                _ if tree.is_function(ancestor) && self.registration_time_callback(ancestor) => {
                    self.callback_count(ancestor, site)
                }
                _ => {
                    child = ancestor;
                    continue;
                }
            };
            let Some(count) = count else {
                return Population::Unknown;
            };
            total = match total.checked_mul(count) {
                Some(total) if total <= MAX_ITERATIONS => total,
                _ => return Population::Unknown,
            };
            child = ancestor;
        }
        Population::Known(u32::try_from(total).unwrap_or(u32::MAX))
    }

    /// Whether the registration root reaches this site through the existing straight-line proof.
    /// Loop counts remain a separate population fact; a condition or early exit refuses this one.
    pub(crate) fn registration_is_unconditional(&mut self, site: NodeId) -> bool {
        let tree = self.tree;
        let root = self.registration_root.unwrap_or(tree.root());
        // Count-only rows establish no destructuring, default-parameter or assignment entry
        // proof. Read the existing fresh-binding fact for loops and plain callback identifiers.
        let mut child = site;
        if tree
            .ancestors(site)
            .take_while(|&node| node != root)
            .any(|node| {
                let loop_body = tree.kind(node) == "ForOfStatement"
                    && matches!(loop_part(tree, node, child), LoopPart::Body);
                child = node;
                (loop_body
                    && tree
                        .child(node, "left")
                        .is_none_or(|left| !crate::lang::fresh_loop_binding(tree, left)))
                    || (tree.is_function(node)
                        && (tree.flag(node, "generator")
                            || tree.flag(node, "async")
                            || tree.list_entries(node, "params").any(|parameter| {
                                parameter
                                    .is_none_or(|parameter| tree.kind(parameter) != "Identifier")
                            })))
            })
        {
            return false;
        }
        let body = self
            .registration_root
            .and_then(|function| tree.child(function, "body"))
            .unwrap_or(root);
        !*self
            .early_exits
            .entry(root)
            .or_insert_with(|| jumps(tree, body))
            && self.unconditional(site, body)
    }

    /// One loop statement's iteration count, when its body registers `site` unconditionally.
    fn loop_count(&mut self, statement: NodeId, site: NodeId) -> Option<u64> {
        let tree = self.tree;
        let body = tree.child(statement, "body")?;
        if !self.unconditional(site, body) {
            return None;
        }
        if let Some(&count) = self.loop_counts.get(&statement) {
            return count;
        }
        let count = (!jumps(tree, body))
            .then(|| match tree.kind(statement) {
                "ForOfStatement" if !tree.flag(statement, "await") => tree
                    .child(statement, "right")
                    .and_then(|right| self.iterated_array(right))
                    .and_then(|array| literal_length(tree, array, true)),
                "ForStatement" => self.counted(statement),
                _ => None,
            })
            .flatten();
        self.loop_counts.insert(statement, count);
        count
    }

    /// A `.forEach`/`.map` callback's call count: the receiver literal's present elements. Not a
    /// generator, whose call only creates an iterator and never runs the body.
    fn callback_count(&mut self, function: NodeId, site: NodeId) -> Option<u64> {
        let tree = self.tree;
        let body = tree.child(function, "body")?;
        if !self.unconditional(site, body) {
            return None;
        }
        if let Some(&count) = self.loop_counts.get(&function) {
            return count;
        }
        let call = tree.outer_parent(function)?;
        let callee = tree.inner(tree.child(call, "callee")?);
        let count = (!tree.flag(function, "generator")
            && !tree.flag(call, "optional")
            && !tree.flag(callee, "optional")
            && tree
                .list(call, "arguments")
                .first()
                .copied()
                .flatten()
                .is_some_and(|first| tree.inner(first) == function)
            && blind_to_receiver(tree, function)
            && !jumps(tree, body))
        .then(|| {
            tree.child(callee, "object")
                .and_then(|receiver| self.iterated_array(receiver))
                .and_then(|array| literal_length(tree, array, false))
        })
        .flatten();
        self.loop_counts.insert(function, count);
        count
    }

    /// The array a counted position iterates: the node itself, or the array literal a `const`
    /// binding holds when every use of that binding is a counted position too, so nothing reads
    /// the array in a way that could change its length. Not an exported binding, which another
    /// module may hold, nor in a module that may replace a built-in, so another iteration of the
    /// binding may change it. That signal also covers a read of the global `eval`, which may write
    /// any binding in scope, and a member with a computed name, which may name an iteration method.
    fn iterated_array(&mut self, node: NodeId) -> Option<NodeId> {
        let tree = self.tree;
        let node = tree.inner(node);
        if tree.kind(node) != "Identifier" {
            return Some(node);
        }
        if self.scopes.may_replace_builtins() {
            return None;
        }
        let id = self.scopes.symbol_at(tree.span(node).start)?;
        if let Some(&array) = self.iterated_arrays.get(&id) {
            return array;
        }
        let array = self.const_array(id);
        self.iterated_arrays.insert(id, array);
        array
    }

    /// The array literal `id` is declared with, when every use of it is a counted position that
    /// runs after the declaration initializes the binding (see [`proof::initialized`]): a read
    /// in the temporal dead zone throws, and a caught throw leaves the file collecting without the
    /// loop.
    fn const_array(&self, id: SymbolId) -> Option<NodeId> {
        let tree = self.tree;
        let symbol = self.scopes.symbol(id);
        let Declaration::Variable(declarator) = symbol.declaration else {
            return None;
        };
        let declaration = tree.parent(declarator)?;
        let enclosing = tree.parent(declaration)?;
        let init = tree.inner(tree.child(declarator, "init")?);
        (tree.text(declaration, "kind") == Some("const")
            && tree.kind(enclosing) != "ExportNamedDeclaration"
            && tree
                .child(declarator, "id")
                .is_some_and(|id| tree.kind(id) == "Identifier")
            && tree.kind(init) == "ArrayExpression"
            && proof::unwritten(self.scopes, id).is_some()
            && symbol.references.iter().all(|reference| {
                reference.node.is_some_and(|identifier| {
                    proof::initialized(tree, declarator, identifier).is_some()
                        && counted_position(tree, identifier)
                })
            }))
        .then_some(init)
    }

    /// `for (let i = A; i < B; i++)` with integer literal bounds and a counter only the update
    /// writes. `<=` counts the bound; `++i` is `i++` here. Only `let`: a `var` counter can be
    /// redeclared, and so reassigned, by a declaration that is not a reference.
    fn counted(&self, statement: NodeId) -> Option<u64> {
        let tree = self.tree;
        let init = tree.child(statement, "init")?;
        if tree.kind(init) != "VariableDeclaration" || tree.text(init, "kind") != Some("let") {
            return None;
        }
        let [Some(declarator)] = tree.list(init, "declarations")[..] else {
            return None;
        };
        let counter = tree.child(declarator, "id")?;
        if tree.kind(counter) != "Identifier" {
            return None;
        }
        let start = integer(tree, tree.child(declarator, "init")?)?;
        let test = tree.child(statement, "test")?;
        let inclusive = match (tree.kind(test), tree.text(test, "operator")) {
            ("BinaryExpression", Some("<")) => false,
            ("BinaryExpression", Some("<=")) => true,
            _ => return None,
        };
        let bound = integer(tree, tree.child(test, "right")?)?;
        let update = tree.child(statement, "update")?;
        let symbol = self.scopes.symbol_at(tree.span(counter).start)?;
        let same = |node: NodeId| {
            tree.kind(node) == "Identifier"
                && self.scopes.symbol_at(tree.span(node).start) == Some(symbol)
        };
        if !same(tree.inner(tree.child(test, "left")?))
            || tree.kind(update) != "UpdateExpression"
            || tree.text(update, "operator") != Some("++")
            || !tree
                .child(update, "argument")
                .is_some_and(|argument| same(tree.inner(argument)))
        {
            return None;
        }
        // Only the update writes the counter: not the body, the test, or a closure anywhere.
        let update_span = tree.span(update);
        let binding = tree.span(counter);
        if self
            .scopes
            .symbol(symbol)
            .references
            .iter()
            .any(|reference| {
                reference.write
                    && reference.span != binding
                    && !update_span.contains(reference.span)
            })
        {
            return None;
        }
        let end = if inclusive {
            bound.checked_add(1)?
        } else {
            bound
        };
        u64::try_from(end.saturating_sub(start).max(0)).ok()
    }
}

/// Evaluation is necessary but not sufficient: retain the supported string/callback overload.
fn registration_inputs_complete(
    proof: &mut OperandProof<'_>,
    call: NodeId,
    dialect: &Dialect,
) -> bool {
    let parsed = proof.parsed();
    let tree = &parsed.tree;
    let mut arguments = tree.list_entries(call, "arguments");
    if arguments.len() != 2 || !proof.spend(2) {
        return false;
    }
    let (Some(Some(title)), Some(Some(callback))) = (arguments.next(), arguments.next()) else {
        return false;
    };
    if proof.value(title, &mut 4096) != OperandCompletion::Proved
        || proof.value(callback, &mut 4096) != OperandCompletion::Proved
        || !matches!(
            tree.kind(tree.inner(callback)),
            "ArrowFunctionExpression" | "FunctionExpression"
        )
        || !proof.spend(256)
    {
        return false;
    }
    let Some((_, copied)) = super::titles::title_within(parsed, title, proof.remaining().min(4096))
    else {
        return false;
    };
    if !proof.spend(copied) {
        return false;
    }
    let Some(mut callee) = tree.child(call, "callee") else {
        return false;
    };
    let mut invoked = false;
    let mut used_data = false;
    loop {
        let Some(inner) = proof.inner(callee) else {
            return false;
        };
        callee = inner;
        if !proof.spend(1) || tree.flag(callee, "optional") {
            return false;
        }
        match tree.kind(callee) {
            "Identifier" => return true,
            "MemberExpression" if !tree.flag(callee, "computed") => {
                let Some(object) = tree.child(callee, "object") else {
                    return false;
                };
                callee = object;
            }
            "CallExpression" | "TaggedTemplateExpression" => {
                // Data construction does not prove an additional receiver invocation completes.
                if used_data {
                    return false;
                }
                let tagged = tree.kind(callee) == "TaggedTemplateExpression";
                let input = if tagged {
                    tree.child(callee, "quasi")
                } else {
                    Some(callee)
                };
                let Some(input) = input else { return false };
                if !tree
                    .list_entries(input, if tagged { "expressions" } else { "arguments" })
                    .all(|argument| {
                        argument.is_some_and(|argument| {
                            if tagged || invoked {
                                table_value_completes(proof, argument)
                            } else {
                                table_input_completes(
                                    proof,
                                    argument,
                                    callee,
                                    dialect,
                                    &mut used_data,
                                )
                            }
                        })
                    })
                {
                    return false;
                }
                invoked = true;
                let Some(next) = tree.child(callee, if tagged { "tag" } else { "callee" }) else {
                    return false;
                };
                callee = next;
            }
            _ => return false,
        }
    }
}

/// Preserve established value proofs before the shared AST fact admits wider table data.
fn table_input_completes(
    proof: &mut OperandProof<'_>,
    input: NodeId,
    factory: NodeId,
    dialect: &Dialect,
    used_data: &mut bool,
) -> bool {
    if table_value_completes(proof, input) {
        return true;
    }
    let tree = &proof.parsed().tree;
    let Some(callee) = tree
        .child(factory, "callee")
        .and_then(|callee| proof.inner(callee))
    else {
        return false;
    };
    if tree.list_entries(factory, "arguments").len() != 1
        || tree.kind(callee) != "MemberExpression"
        || tree.flag(callee, "computed")
        || tree.flag(callee, "optional")
        || !matches!(
            tree.child(callee, "property")
                .and_then(|property| tree.text(property, "name"))
                .and_then(|name| dialect.chain_member(name)),
            Some(Chain::Table(_))
        )
    {
        return false;
    }
    let complete =
        !proof.limited() && proof.primitive_data(input, &mut 4096) == OperandCompletion::Proved;
    *used_data |= complete;
    complete
}

/// Keep the existing bounded reader's complete route and work allowance ahead of new admissions.
fn table_value_completes(proof: &mut OperandProof<'_>, input: NodeId) -> bool {
    if proof.value(input, &mut 4096) != OperandCompletion::Proved || !proof.spend(256) {
        return false;
    }
    let Some((value, copied)) = super::titles::value_within(
        proof.parsed(),
        input,
        &HashMap::new(),
        proof.remaining().min(4096),
    ) else {
        return false;
    };
    if !proof.spend(copied) {
        return false;
    }
    let mut values = vec![&value];
    while let Some(value) = values.pop() {
        if !proof.spend(1) {
            return false;
        }
        match value {
            Value::Object(_) => return false,
            Value::Array(items) => {
                if !proof.spend(items.len()) {
                    return false;
                }
                values.extend(items);
            }
            _ => {}
        }
    }
    true
}

/// Where a node sits in a loop statement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LoopPart {
    /// The body, run once per iteration and counted by [`Normalizer::loop_count`].
    Body,
    /// A part evaluated once each time the loop is entered: a `for` initializer, or the iterable
    /// of a `for...of` or `for...in`.
    Once,
    /// A part evaluated a number of times not proved: a condition, an update, a loop's binding.
    Repeated,
}

/// Which [`LoopPart`] of `statement` its direct child `child` is.
fn loop_part(tree: &Tree, statement: NodeId, child: NodeId) -> LoopPart {
    if tree.child(statement, "body") == Some(child) {
        return LoopPart::Body;
    }
    let once = match tree.kind(statement) {
        "ForStatement" => "init",
        "ForOfStatement" | "ForInStatement" => "right",
        _ => return LoopPart::Repeated,
    };
    if tree.child(statement, once) == Some(child) {
        LoopPart::Once
    } else {
        LoopPart::Repeated
    }
}

/// The element count of an array literal Vitest iterates: `for...of` visits holes, the array
/// methods skip them. A spread hides the count.
fn literal_length(tree: &Tree, node: NodeId, holes: bool) -> Option<u64> {
    let array = tree.inner(node);
    if tree.kind(array) != "ArrayExpression" {
        return None;
    }
    let elements = tree.list(array, "elements");
    if elements
        .iter()
        .flatten()
        .any(|&element| tree.kind(element) == "SpreadElement")
    {
        return None;
    }
    let count = if holes {
        elements.len()
    } else {
        elements.iter().flatten().count()
    };
    u64::try_from(count).ok()
}

/// Whether `identifier` is iterated where only its length is read: the iterable of a `for...of`
/// without `await`, or the receiver of a `.forEach`/`.map` call whose callback is written inline
/// and cannot reach the array ([`blind_to_receiver`]).
fn counted_position(tree: &Tree, identifier: NodeId) -> bool {
    let Some(parent) = tree.outer_parent(identifier) else {
        return false;
    };
    match tree.kind(parent) {
        "ForOfStatement" => {
            !tree.flag(parent, "await")
                && tree
                    .child(parent, "right")
                    .is_some_and(|right| tree.inner(right) == identifier)
        }
        "MemberExpression" => {
            tree.child(parent, "object")
                .is_some_and(|object| tree.inner(object) == identifier)
                && !tree.flag(parent, "optional")
                && matches!(
                    tree.child(parent, "property")
                        .and_then(|property| tree.text(property, "name")),
                    Some("forEach" | "map")
                )
                && tree.outer_parent(parent).is_some_and(|call| {
                    tree.kind(call) == "CallExpression"
                        && !tree.flag(call, "optional")
                        && tree
                            .child(call, "callee")
                            .is_some_and(|callee| tree.inner(callee) == parent)
                        && tree
                            .list(call, "arguments")
                            .first()
                            .copied()
                            .flatten()
                            .map(|first| tree.inner(first))
                            .is_some_and(|callback| {
                                matches!(
                                    tree.kind(callback),
                                    "ArrowFunctionExpression" | "FunctionExpression"
                                ) && blind_to_receiver(tree, callback)
                            })
                })
        }
        _ => false,
    }
}

/// An integer numeric literal, negated at most once.
fn integer(tree: &Tree, node: NodeId) -> Option<i64> {
    let node = tree.inner(node);
    if tree.kind(node) == "UnaryExpression" && tree.text(node, "operator") == Some("-") {
        return integer(tree, tree.child(node, "argument")?)?.checked_neg();
    }
    if tree.kind(node) != "Literal" {
        return None;
    }
    let Field::Value(Value::Number(number)) = tree.field_of(node, "value") else {
        return None;
    };
    let value = number.as_f64()?;
    (value.fract() == 0.0 && value.abs() <= 9_007_199_254_740_991.0).then_some(value as i64)
}

impl Normalizer<'_> {
    /// Whether `site` runs exactly once each time `body` runs: the path between them is straight
    /// line. Only blocks, expression statements, calls, wrappers, a nested loop's body (counted
    /// on its own) or a part it evaluates once, and the body of a callback that cannot return or
    /// throw early are allowed; any other node on the path (a branch, a parameter default, a
    /// declared function) refuses the count.
    fn unconditional(&mut self, site: NodeId, body: NodeId) -> bool {
        let tree = self.tree;
        // A concise arrow's body is the registration itself.
        if site == body {
            return true;
        }
        let mut child = site;
        // The body itself is on the path: an unbraced `if` or a concise `&&` body is a branch.
        for node in tree.ancestors(site) {
            let straight = match tree.kind(node) {
                "Program"
                | "BlockStatement"
                | "ExpressionStatement"
                | "ParenthesizedExpression" => true,
                kind if kind.starts_with("TS") && tree.wrapped_expression(node).is_some() => true,
                // Callee and arguments both evaluate; an optional call is a `ChainExpression`.
                "CallExpression" => true,
                // [`Normalizer::population`] has already refused a site in a repeated loop part
                // below this one, and counts a nested loop's body itself.
                "ForStatement" | "ForInStatement" | "ForOfStatement" | "WhileStatement"
                | "DoWhileStatement" => true,
                // Only a suite callback (run once by its registration) or an iteration callback
                // (counted on its own); any other callee decides how often a callback runs. A
                // parameter default sits in a pattern, which the last arm refuses.
                "ArrowFunctionExpression" | "FunctionExpression" => {
                    (self.structure.suites.contains_key(&node)
                        || self.registration_time_callback(node))
                        && !*self
                            .early_exits
                            .entry(node)
                            .or_insert_with(|| jumps(tree, child))
                }
                _ => false,
            };
            if !straight {
                return false;
            }
            if node == body {
                return true;
            }
            child = node;
        }
        false
    }
}

/// Whether a `.forEach`/`.map` callback cannot reach the array it iterates, so cannot change how
/// many times it runs: at most two parameters, none a rest element, and no `arguments` read.
fn blind_to_receiver(tree: &Tree, function: NodeId) -> bool {
    let parameters = tree.list(function, "params");
    parameters.len() <= 2
        && parameters
            .iter()
            .flatten()
            .all(|&parameter| tree.kind(parameter) != "RestElement")
        && (tree.kind(function) == "ArrowFunctionExpression"
            || !tree.descendants(function).any(|node| {
                tree.kind(node) == "Identifier" && tree.text(node, "name") == Some("arguments")
            }))
}

/// Whether `body` holds a jump outside its nested functions that could end an iteration early.
fn jumps(tree: &Tree, body: NodeId) -> bool {
    #[cfg(test)]
    JUMP_SCANS.with(|scans| scans.set(scans.get() + 1));
    tree.descendants(body).any(|node| {
        matches!(
            tree.kind(node),
            "BreakStatement" | "ContinueStatement" | "ReturnStatement" | "ThrowStatement"
        ) && !tree
            .ancestors(node)
            .take_while(|&ancestor| ancestor != body)
            .any(|ancestor| tree.is_function(ancestor))
    })
}
