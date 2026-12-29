//! ESTree shapes several layers read: specifier names, property keys, pattern bindings.

use super::{Declaration, Field, NodeId, Parsed, Scopes, SymbolId, Tree};
use std::collections::HashSet;

impl Parsed {
    /// Bindings named by the runtime metadata annotations of decorated declarations.
    pub(crate) fn decorator_metadata_imports(&self) -> HashSet<SymbolId> {
        let tree = &self.tree;
        let decorated = |node| !tree.list(node, "decorators").is_empty();
        let mut imports = HashSet::new();
        let mut record = |node, field| {
            let imported = annotation_root(tree, node, field)
                .and_then(|name| self.scopes.symbol_at(tree.span(name).start))
                .filter(|&symbol| {
                    matches!(
                        self.scopes.symbol(symbol).declaration,
                        Declaration::Import { .. }
                    )
                });
            if let Some(symbol) = imported {
                imports.insert(symbol);
            }
        };
        for node in tree.nodes() {
            match tree.kind(node) {
                "PropertyDefinition" if decorated(node) && !tree.flag(node, "declare") => {
                    record(node, "typeAnnotation");
                }
                "MethodDefinition" => {
                    let Some(function) = tree.child(node, "value") else {
                        continue;
                    };
                    if tree.child(function, "body").is_none() {
                        continue;
                    }
                    let params = tree.list(function, "params");
                    let constructor = tree.text(node, "kind") == Some("constructor");
                    let class_decorated = constructor
                        && tree
                            .parent(node)
                            .and_then(|body| tree.parent(body))
                            .is_some_and(decorated);
                    if !decorated(node)
                        && !class_decorated
                        && !params.iter().flatten().any(|&param| {
                            decorated(param) || decorated(annotated_parameter(tree, param))
                        })
                    {
                        continue;
                    }
                    record(function, "returnType");
                    for param in params.into_iter().flatten() {
                        record(annotated_parameter(tree, param), "typeAnnotation");
                    }
                }
                _ => {}
            }
        }
        imports
    }
}

/// The parameter syntax carrying the top-level annotation used in emitted metadata.
fn annotated_parameter(tree: &Tree, param: NodeId) -> NodeId {
    let param = tree.child(param, "parameter").unwrap_or(param);
    tree.child(param, "left").unwrap_or(param)
}

/// The lexical root of a directly named type in a runtime metadata position.
fn annotation_root(tree: &Tree, node: NodeId, field: &str) -> Option<NodeId> {
    let mut name = tree.child(tree.child(node, field)?, "typeAnnotation")?;
    while tree.kind(name) == "TSParenthesizedType" {
        name = tree.child(name, "typeAnnotation")?;
    }
    if tree.kind(name) != "TSTypeReference" {
        return None;
    }
    name = tree.child(name, "typeName")?;
    while tree.kind(name) == "TSQualifiedName" {
        name = tree.child(name, "left")?;
    }
    (tree.kind(name) == "Identifier"
        && !tree
            .ancestors(node)
            .any(|parent| tree.erased_declaration(parent)))
    .then_some(name)
}

/// Whether a subtree reads its surrounding invocation's receiver or implicit arguments.
/// Arrow functions and computed class keys inherit them; ordinary functions, field initializers
/// and static blocks bind their own.
/// Meta properties are not receiver reads: test callbacks and admitted runner helpers are
/// invoked as plain calls, so `new.target` is absent in those frames. Constructed runners are
/// refused by inventory. `import.meta` is fixed per module; cross-module expansion checks its
/// provenance separately before admitting a helper.
/// `scopes` must be the scopes of `tree`'s module, whose answers it keeps.
pub fn uses_receiver(tree: &Tree, scopes: &Scopes, root: NodeId) -> bool {
    let known = scopes.receivers.borrow().get(&root).copied();
    if let Some(known) = known {
        return known;
    }
    let reads = reads_receiver(tree, scopes, root);
    scopes.receivers.borrow_mut().insert(root, reads);
    reads
}

/// [`uses_receiver`], walked.
fn reads_receiver(tree: &Tree, scopes: &Scopes, root: NodeId) -> bool {
    let binds = |ancestor, read| {
        matches!(
            tree.kind(ancestor),
            "FunctionExpression" | "FunctionDeclaration" | "StaticBlock"
        ) || (matches!(
            tree.kind(ancestor),
            "PropertyDefinition" | "AccessorProperty"
        ) && tree
            .child(ancestor, "value")
            .is_some_and(|value| tree.span(value).contains(tree.span(read))))
    };
    std::iter::once(root)
        .chain(tree.descendants(root))
        .any(|node| {
            let reads = matches!(tree.kind(node), "ThisExpression" | "Super")
                || (tree.kind(node) == "Identifier"
                    && tree.text(node, "name") == Some("arguments")
                    && matches!(
                        scopes.name_at(tree.span(node).start),
                        Some(super::Name::Reference(_))
                    ));
            reads
                && (node == root
                    || !tree
                        .ancestors(node)
                        .take_while(|&ancestor| ancestor != root)
                        .chain(std::iter::once(root))
                        .any(|ancestor| binds(ancestor, node)))
        })
}

/// The name an import or export specifier's `imported`, `local` or `exported` field spells.
pub fn export_name(tree: &Tree, name: NodeId) -> String {
    tree.text(name, "name")
        .or_else(|| tree.text(name, "value"))
        .unwrap_or_default()
        .to_owned()
}

/// The static name of an object pattern or literal property's key.
pub fn property_name(tree: &Tree, property: NodeId) -> Option<&str> {
    let key = tree.child(property, "key")?;
    match tree.kind(key) {
        "Identifier" if !tree.flag(property, "computed") => tree.text(key, "name"),
        "Literal" => tree.text(key, "value"),
        _ => None,
    }
}

/// The static name a member expression reads: `.name`, or a string key in brackets.
pub fn member_name(tree: &Tree, member: NodeId) -> Option<&str> {
    let property = tree.child(member, "property")?;
    if tree.flag(member, "computed") {
        computed_string_name(tree, property)
    } else {
        tree.text(property, "name")
    }
}

/// A computed key whose string literal survives transparent expression wrappers.
fn computed_string_name(tree: &Tree, key: NodeId) -> Option<&str> {
    let key = tree.inner(key);
    (tree.kind(key) == "Literal")
        .then(|| tree.text(key, "value"))
        .flatten()
}

/// The element defined at a literal index on a freshly constructed array.
/// Holes do not define properties, and an earlier spread makes the index unknown.
pub(crate) fn fresh_array_own_slot(tree: &Tree, member: NodeId) -> Option<NodeId> {
    let member = tree.inner(member);
    if tree.kind(member) != "MemberExpression" || !tree.flag(member, "computed") {
        return None;
    }
    let array = tree.inner(tree.child(member, "object")?);
    if tree.kind(array) != "ArrayExpression" {
        return None;
    }
    let key = tree.inner(tree.child(member, "property")?);
    if tree.kind(key) != "Literal" {
        return None;
    }
    let index = match tree.field_of(key, "value") {
        Field::Value(serde_json::Value::Number(value)) => {
            let number = value.as_f64()?;
            if number.fract() != 0.0 || !(0.0..f64::from(u32::MAX)).contains(&number) {
                return None;
            }
            number as u32
        }
        Field::Value(serde_json::Value::String(key)) => {
            let index = key.parse::<u32>().ok()?;
            if index == u32::MAX || index.to_string() != *key {
                return None;
            }
            index
        }
        _ => return None,
    };
    let index = usize::try_from(index).ok()?;
    let Field::List(elements) = tree.field_of(array, "elements") else {
        return None;
    };
    let Field::Node(element) = *elements.get(index)? else {
        return None;
    };
    (!elements[..=index]
        .iter()
        .any(|field| matches!(field, Field::Node(node) if tree.kind(*node) == "SpreadElement")))
    .then_some(element)
}

/// A uniquely named own data field's initializer and the properties evaluated before it.
/// A spread or unknown key can introduce a competing definition.
pub(crate) fn fresh_object_own_field(tree: &Tree, member: NodeId) -> Option<(NodeId, &[Field])> {
    let link = callee_link(tree, member)?;
    let CalleeLinkKind::Member(Some(name)) = link.kind else {
        return None;
    };
    if tree.flag(link.node, "optional") {
        return None;
    }
    let object = tree.inner(link.input);
    if tree.kind(object) != "ObjectExpression" {
        return None;
    }
    let Field::List(properties) = tree.field_of(object, "properties") else {
        return None;
    };
    let mut selected = None;
    for (index, field) in properties.iter().enumerate() {
        let Field::Node(property) = *field else {
            return None;
        };
        if tree.kind(property) != "Property" {
            return None;
        }
        let computed = tree.flag(property, "computed");
        let field_name = if computed {
            computed_string_name(tree, tree.child(property, "key")?)
        } else {
            property_name(tree, property)
        }?;
        if field_name != name {
            continue;
        }
        let data = !tree.flag(property, "method") && tree.text(property, "kind") == Some("init");
        // The colon form sets the prototype and supplies no own field.
        if name == "__proto__" && !computed && data && !tree.flag(property, "shorthand") {
            continue;
        }
        if selected.is_some() || !data {
            return None;
        }
        selected = Some((tree.child(property, "value")?, &properties[..index]));
    }
    selected
}

/// The structural operation between a callee expression and its immediate input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CalleeLinkKind<'t> {
    /// A member read; a dynamic key has no proved name but still has an object and anchor.
    Member(Option<&'t str>),
    /// A call, whose arguments remain available on the original node.
    Call,
    /// A template invocation, distinct from a call with arguments.
    Tagged,
}

/// One borrowed link, retaining the source identity of the expression that owns it.
pub(crate) struct CalleeLink<'t> {
    /// The member, call or tag expression, past transparent wrappers.
    pub node: NodeId,
    /// Its object, callee or tag, before removing that input's transparent wrappers.
    pub input: NodeId,
    /// Syntax only: no framework or binding interpretation.
    pub kind: CalleeLinkKind<'t>,
}

/// One inward callee link. Unknown member names remain structural links; other shapes end a path.
pub(crate) fn callee_link(tree: &Tree, node: NodeId) -> Option<CalleeLink<'_>> {
    let node = tree.inner(node);
    let (field, kind) = match tree.kind(node) {
        "MemberExpression" => ("object", CalleeLinkKind::Member(member_name(tree, node))),
        "CallExpression" => ("callee", CalleeLinkKind::Call),
        "TaggedTemplateExpression" => ("tag", CalleeLinkKind::Tagged),
        _ => return None,
    };
    Some(CalleeLink {
        node,
        input: tree.child(node, field)?,
        kind,
    })
}

/// A direct child's structural role in its parent's value, without interpreting an API.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ValueRole<'t> {
    /// Parentheses, `as`, `satisfies` or non-null syntax around the expression.
    Transparent,
    /// An angle-bracket TypeScript assertion around its expression.
    TypeAssertion,
    /// Type arguments applied to a value separately from a call's own type arguments.
    Instantiation,
    /// The input of a member, call or tagged invocation; its result still needs interpretation.
    Callee(CalleeLinkKind<'t>),
    /// The initial value of a binding, without claiming what that binding later does.
    Initializer,
    /// A local/default export operand, without claiming the exported value is inert.
    Exported,
    /// An operand consumed by a unary operation, distinct from other consuming positions.
    UnaryOperand,
    /// An operand whose value can supply the result when that operand is evaluated.
    Result,
    /// A value held in an array, object, property or spread.
    Contained,
    /// A tested left operand; its operator lets the consumer retain its value eligibility policy.
    LogicalLeft(&'t str),
    /// A condition, discarded operand or operation computing a new value from its input.
    Consumed,
    /// No result-flow fact, without claiming the use has no effects or cannot escape.
    Other,
}

impl Tree {
    /// The operand supplying a sequence's value; preceding operands still evaluate.
    pub(crate) fn sequence_result(&self, node: NodeId) -> Option<NodeId> {
        self.sequence_parts(node).map(|(result, _)| result)
    }

    /// A sequence's selected operand and its preceding operands in evaluation order.
    pub(crate) fn sequence_parts(
        &self,
        node: NodeId,
    ) -> Option<(NodeId, impl Iterator<Item = Option<NodeId>> + '_)> {
        if self.kind(node) != "SequenceExpression" {
            return None;
        }
        let Field::List(items) = self.field_of(node, "expressions") else {
            return None;
        };
        let (Field::Node(last), prefix) = items.split_last()? else {
            return None;
        };
        Some((
            *last,
            prefix.iter().map(|operand| match operand {
                Field::Node(node) => Some(*node),
                _ => None,
            }),
        ))
    }

    /// The final selected value across nested sequences and transparent expression wrappers.
    pub(crate) fn final_sequence_result(&self, node: NodeId) -> Option<NodeId> {
        let mut result = self.inner(self.sequence_result(self.inner(node))?);
        while let Some(next) = self.sequence_result(result) {
            result = self.inner(next);
        }
        Some(result)
    }

    /// The final sequence operand when every discarded operand is a primitive literal.
    pub(crate) fn literal_sequence_result(&self, node: NodeId) -> Option<NodeId> {
        let mut node = self.inner(node);
        if self.kind(node) != "SequenceExpression" {
            return None;
        }
        while self.kind(node) == "SequenceExpression" {
            let (result, mut prefix) = self.sequence_parts(node)?;
            if !prefix.all(|operand| {
                operand.is_some_and(|operand| super::primitive(self, self.inner(operand)))
            }) {
                return None;
            }
            node = self.inner(result);
        }
        Some(node)
    }

    /// The opening argument delimiter after the parsed callee and any erased type arguments.
    pub(crate) fn call_arguments_start(&self, source: &str, call: NodeId) -> Option<u32> {
        if self.kind(call) != "CallExpression" {
            return None;
        }
        let type_arguments = self.child(call, "typeArguments");
        let before = type_arguments.or_else(|| self.child(call, "callee"))?;
        let mut optional = type_arguments.is_none() && self.flag(call, "optional");
        let end = self.span(call).end;
        let mut gap = source.get(self.span(before).end as usize..end as usize)?;
        loop {
            gap = gap.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
            if let Some(comment) = gap.strip_prefix("//") {
                gap = &comment[comment.find(['\n', '\r', '\u{2028}', '\u{2029}'])?..];
            } else if let Some(comment) = gap.strip_prefix("/*") {
                gap = &comment[comment.find("*/")? + 2..];
            } else if optional {
                gap = gap.strip_prefix("?.")?;
                optional = false;
            } else {
                return gap.starts_with('(').then_some(end - gap.len() as u32);
            }
        }
    }

    /// An edge selecting the child's existing value, without proving guards or prefixes inert.
    /// Awaiting and assignments can perform additional operations and establish no such fact.
    pub(crate) fn selects_value(&self, outer: NodeId, inner: NodeId) -> bool {
        self.parent(inner) == Some(outer)
            && match self.kind(outer) {
                "ConditionalExpression" => {
                    self.child(outer, "consequent") == Some(inner)
                        || self.child(outer, "alternate") == Some(inner)
                }
                "LogicalExpression" => self.child(outer, "right") == Some(inner),
                _ => self.sequence_result(outer) == Some(inner),
            }
    }
}

/// The role of one actual parent/child edge. Unknown positions establish no result flow.
pub(crate) fn value_role(tree: &Tree, outer: NodeId, inner: NodeId) -> ValueRole<'_> {
    if tree.parent(inner) != Some(outer) {
        return ValueRole::Other;
    }
    if tree.selects_value(outer, inner) {
        return ValueRole::Result;
    }
    let holds = |field| tree.child(outer, field) == Some(inner);
    match tree.kind(outer) {
        "ParenthesizedExpression"
        | "TSAsExpression"
        | "TSSatisfiesExpression"
        | "TSNonNullExpression" => {
            if holds("expression") {
                ValueRole::Transparent
            } else {
                ValueRole::Other
            }
        }
        "TSTypeAssertion" if holds("expression") => ValueRole::TypeAssertion,
        "TSInstantiationExpression" if holds("expression") => ValueRole::Instantiation,
        "VariableDeclarator" if holds("init") => ValueRole::Initializer,
        "ExportSpecifier" | "ExportDefaultDeclaration" => ValueRole::Exported,
        "UnaryExpression" => ValueRole::UnaryOperand,
        "AwaitExpression" if holds("argument") => ValueRole::Result,
        "ArrayExpression" | "ObjectExpression" | "SpreadElement" => ValueRole::Contained,
        "Property" => {
            if holds("value") {
                ValueRole::Contained
            } else {
                ValueRole::Consumed
            }
        }
        "ConditionalExpression" => ValueRole::Consumed,
        "LogicalExpression" if holds("left") => tree
            .text(outer, "operator")
            .map_or(ValueRole::Other, ValueRole::LogicalLeft),
        "SequenceExpression" => ValueRole::Consumed,
        "AssignmentExpression" => {
            if !holds("right") {
                ValueRole::Other
            } else if matches!(
                tree.text(outer, "operator"),
                Some("=" | "||=" | "&&=" | "??=")
            ) {
                ValueRole::Result
            } else {
                ValueRole::Consumed
            }
        }
        "BinaryExpression" | "TemplateLiteral" => ValueRole::Consumed,
        _ => match callee_link(tree, outer) {
            Some(link) if link.node == outer && link.input == inner => ValueRole::Callee(link.kind),
            _ => ValueRole::Other,
        },
    }
}

/// Logical operands that could supply a callable value, without proving guard reachability.
/// A callable is truthy and non-null: an AND-left value cannot be its result, whereas OR and
/// coalescing can yield either operand. Flatten logical and conditional selection without adding
/// recursive frames; a conditional's guard never supplies its result.
pub(crate) fn logical_results(tree: &Tree, node: NodeId) -> impl Iterator<Item = NodeId> + '_ {
    let mut pending = vec![node];
    std::iter::from_fn(move || {
        while let Some(node) = pending.pop() {
            let node = tree.inner(node);
            let fields = match tree.kind(node) {
                "LogicalExpression" => ["right", "left"],
                "ConditionalExpression" => ["alternate", "consequent"],
                _ => return Some(node),
            };
            for child in fields
                .into_iter()
                .filter_map(|field| tree.child(node, field))
            {
                if matches!(
                    value_role(tree, node, child),
                    ValueRole::Result | ValueRole::LogicalLeft("||" | "??")
                ) {
                    pending.push(child);
                }
            }
        }
        None
    })
}

/// Every symbol a binding pattern declares, in source order.
pub fn bound_symbols(tree: &Tree, scopes: &Scopes, pattern: NodeId) -> Vec<SymbolId> {
    let mut symbols = Vec::new();
    let mut pending = vec![pattern];
    while let Some(node) = pending.pop() {
        match tree.kind(node) {
            "Identifier" => symbols.extend(scopes.symbol_at(tree.span(node).start)),
            "ObjectPattern" => {
                pending.extend(tree.list(node, "properties").into_iter().flatten().rev())
            }
            "ArrayPattern" => {
                pending.extend(tree.list(node, "elements").into_iter().flatten().rev())
            }
            "Property" => pending.extend(tree.child(node, "value")),
            "RestElement" => pending.extend(tree.child(node, "argument")),
            "AssignmentPattern" => pending.extend(tree.child(node, "left")),
            "TSParameterProperty" => pending.extend(tree.child(node, "parameter")),
            _ => {}
        }
    }
    symbols
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::{parse, Parsed};
    use std::path::Path;

    /// The body node of the first arrow function in `source`.
    fn arrow_body(source: &str) -> (Parsed, NodeId) {
        let parsed = parse(Path::new("a.test.ts"), source).expect("parses");
        let tree = &parsed.tree;
        let arrow = tree
            .nodes()
            .find(|&node| tree.kind(node) == "ArrowFunctionExpression")
            .expect("an arrow");
        let body = tree.child(arrow, "body").expect("a body");
        (parsed, body)
    }

    fn body_reads(source: &str) -> bool {
        let (parsed, body) = arrow_body(source);
        uses_receiver(&parsed.tree, &parsed.scopes, body)
    }

    /// Only literal numeric or canonical string indexes can select a known own slot.
    #[test]
    fn fresh_array_slots_require_a_supported_own_index() {
        for (expression, expected) in [
            ("([chosen] as const)[0 as number]", Some("chosen")),
            ("[first, , chosen, ...tail]['2']", Some("chosen")),
            ("[chosen][true]", None),
            ("[chosen][null]", None),
            ("[chosen][0n]", None),
            ("[chosen][/0/]", None),
            ("[chosen][4294967295]", None),
            ("[chosen]['4294967295']", None),
            ("[chosen]['4294967296']", None),
        ] {
            let (parsed, body) = arrow_body(&format!("() => ({expression})"));
            assert_eq!(parsed.parse_errors, 0, "{expression}");
            let tree = &parsed.tree;
            let name =
                fresh_array_own_slot(tree, body).and_then(|element| tree.text(element, "name"));
            assert_eq!(name, expected, "{expression}");
        }
    }

    /// An incomplete owned member or array carries no proof of its selected value.
    #[test]
    fn incomplete_array_members_leave_the_slot_unknown() {
        use serde_json::{json, Value};

        let member = json!({
            "type": "MemberExpression", "start": 0, "end": 6, "computed": true,
            "object": {
                "type": "ArrayExpression", "start": 0, "end": 3,
                "elements": [{ "type": "Identifier", "start": 1, "end": 2, "name": "x" }]
            },
            "property": { "type": "Literal", "start": 4, "end": 5, "value": 0 }
        });
        let complete = Tree::from_json(member.clone()).unwrap();
        assert!(fresh_array_own_slot(&complete, complete.root()).is_some());
        for pointer in ["/object", "/property", "/object/elements"] {
            let mut incomplete = member.clone();
            *incomplete.pointer_mut(pointer).unwrap() = Value::Null;
            let tree = Tree::from_json(incomplete).unwrap();
            assert_eq!(fresh_array_own_slot(&tree, tree.root()), None, "{pointer}");
        }
    }

    /// Selection forwards existing values; await and assignment result edges stay distinct.
    #[test]
    fn selection_results_keep_operation_boundaries() {
        for (expression, selected) in [
            ("condition ? yes : no", &["consequent", "alternate"][..]),
            ("condition && value", &["right"][..]),
            ("await value", &[][..]),
            ("target = value", &[][..]),
        ] {
            let (parsed, body) = arrow_body(&format!("async () => ({expression})"));
            let tree = &parsed.tree;
            let node = tree.inner(body);
            for (field, value) in tree.fields(node) {
                let Field::Node(child) = *value else {
                    continue;
                };
                let field = field.as_ref();
                let selects = selected.contains(&field);
                assert_eq!(
                    tree.selects_value(node, child),
                    selects,
                    "{expression} {field}"
                );
                if selects
                    || field == "argument"
                    || expression == "target = value" && field == "right"
                {
                    assert_eq!(value_role(tree, node, child), ValueRole::Result);
                }
            }
        }
        let (parsed, body) = arrow_body("() => (first, finalValue)");
        let tree = &parsed.tree;
        let node = tree.inner(body);
        let result = tree.sequence_result(node).unwrap();
        assert_eq!(tree.text(result, "name"), Some("finalValue"));
        assert!(tree.selects_value(node, result));
        assert!(!tree.selects_value(node, tree.list(node, "expressions")[0].unwrap()));
    }

    /// Callable result positions depend on selection, not merely a reference in either operand.
    #[test]
    fn logical_results_follow_owned_value_roles() {
        for (expression, expected) in [
            ("left && right", vec!["right"]),
            ("left || right", vec!["left", "right"]),
            ("left ?? right", vec!["left", "right"]),
            ("(left && middle) || right", vec!["middle", "right"]),
            ("(left || middle) && right", vec!["right"]),
            ("left && (flag ? middle : right)", vec!["middle", "right"]),
            (
                "(flag ? left : middle) || right",
                vec!["left", "middle", "right"],
            ),
            ("(flag ? left : middle) && right", vec!["right"]),
            (
                "left && ((middle ?? right) as any)",
                vec!["middle", "right"],
            ),
        ] {
            let (parsed, body) = arrow_body(&format!("() => ({expression})"));
            assert_eq!(parsed.parse_errors, 0);
            let names: Vec<_> = logical_results(&parsed.tree, body)
                .map(|node| parsed.tree.text(node, "name").unwrap())
                .collect();
            assert_eq!(names, expected, "{expression}");
        }
        std::thread::Builder::new()
            .stack_size(1 << 20)
            .spawn(|| {
                let (parsed, body) =
                    arrow_body(&format!("() => {}last", "first || ".repeat(1_000)));
                assert_eq!(parsed.parse_errors, 0);
                assert_eq!(logical_results(&parsed.tree, body).count(), 1_001);
                let (parsed, body) = arrow_body(&format!(
                    "() => {}last",
                    "(flag ? left : right) || ".repeat(1_000)
                ));
                assert_eq!(parsed.parse_errors, 0);
                assert_eq!(logical_results(&parsed.tree, body).count(), 2_001);
            })
            .unwrap()
            .join()
            .unwrap();
    }

    /// Call type arguments and a separate instantiation expression have different owned edges.
    #[test]
    fn type_arguments_keep_their_actual_parent_edges() {
        for (expression, kind) in [
            ("held<any>()", "CallExpression"),
            ("(held<any>)()", "TSInstantiationExpression"),
        ] {
            let (parsed, _) = arrow_body(&format!("() => {expression}"));
            assert_eq!(parsed.parse_errors, 0);
            let tree = &parsed.tree;
            let held = tree
                .nodes()
                .find(|&node| {
                    tree.kind(node) == "Identifier" && tree.text(node, "name") == Some("held")
                })
                .unwrap();
            assert_eq!(tree.kind(tree.parent(held).unwrap()), kind, "{expression}");
        }
    }

    /// Roles distinguish the actual result operand from conditions, keys and other inputs.
    #[test]
    fn value_roles_distinguish_result_positions() {
        use ValueRole::{
            Callee, Consumed, Contained, Exported, Initializer, Instantiation, LogicalLeft, Other,
            Result, Transparent, TypeAssertion, UnaryOperand,
        };
        for (expression, expected) in [
            ("(held as any)", Transparent),
            ("held!", Transparent),
            ("<any>held", TypeAssertion),
            ("held<number>", Instantiation),
            (
                "held.member",
                Callee(CalleeLinkKind::Member(Some("member"))),
            ),
            ("held[key]", Callee(CalleeLinkKind::Member(None))),
            ("held()", Callee(CalleeLinkKind::Call)),
            ("held<any>()", Callee(CalleeLinkKind::Call)),
            ("held`text`", Callee(CalleeLinkKind::Tagged)),
            ("await held", Result),
            ("flag ? held : 0", Result),
            ("flag ? 0 : held", Result),
            ("held ? 1 : 0", Consumed),
            ("0 && held", Result),
            ("held && 0", LogicalLeft("&&")),
            ("held || 0", LogicalLeft("||")),
            ("held ?? 0", LogicalLeft("??")),
            ("(0, held)", Result),
            ("(held, 0)", Consumed),
            ("[held]", Contained),
            ("[...held]", Contained),
            ("({ value: held })", Contained),
            ("({ [held]: 0 })", Consumed),
            ("target = held", Result),
            ("target += held", Consumed),
            ("held = 0", Other),
            ("held ||= 0", Other),
            ("typeof held", UnaryOperand),
            ("held === 0", Consumed),
            ("`${held}`", Consumed),
            ("consume(held)", Other),
            ("() => held", Other),
            ("{ const binding = held; }", Initializer),
            ("{}; export default held", Exported),
            ("{}; export { held }", Exported),
        ] {
            let (parsed, _) = arrow_body(&format!("async () => {expression}"));
            assert_eq!(parsed.parse_errors, 0, "{expression}");
            let tree = &parsed.tree;
            let child = tree
                .nodes()
                .find(|&node| {
                    tree.kind(node) == "Identifier" && tree.text(node, "name") == Some("held")
                })
                .unwrap();
            let parent = tree.parent(child).unwrap();
            assert_eq!(value_role(tree, parent, child), expected, "{expression}");
            assert_eq!(value_role(tree, child, parent), Other, "not a child edge");
        }
    }

    /// Each link keeps its original anchor while walking from the outer invocation to the root.
    #[test]
    fn callee_links_keep_order_and_source_identity() {
        let source = "() => root.alpha(1).beta`text`";
        let (parsed, mut node) = arrow_body(source);
        assert_eq!(parsed.parse_errors, 0);
        let tree = &parsed.tree;
        for (anchor, kind) in [
            ("root.alpha(1).beta`text`", CalleeLinkKind::Tagged),
            ("root.alpha(1).beta", CalleeLinkKind::Member(Some("beta"))),
            ("root.alpha(1)", CalleeLinkKind::Call),
            ("root.alpha", CalleeLinkKind::Member(Some("alpha"))),
        ] {
            let link = callee_link(tree, node).expect("a structural link");
            assert_eq!(link.kind, kind);
            let span = tree.span(link.node);
            assert_eq!(&source[span.start as usize..span.end as usize], anchor);
            node = link.input;
        }
        assert!(callee_link(tree, node).is_none());
        assert_eq!(tree.text(node, "name"), Some("root"));
    }

    /// Transparent syntax and static keys do not change the underlying member's identity.
    #[test]
    fn callee_links_unwrap_members_without_deciding_dynamic_names() {
        for (expression, anchor) in [
            ("root.a", "root.a"),
            ("(root.a)", "root.a"),
            ("(root as any).a", "(root as any).a"),
            ("(root!.a satisfies unknown)", "root!.a"),
            ("root['a']", "root['a']"),
            ("root[('a' as const)]", "root[('a' as const)]"),
        ] {
            let source = format!("() => {expression}");
            let (parsed, node) = arrow_body(&source);
            assert_eq!(parsed.parse_errors, 0);
            let tree = &parsed.tree;
            let link = callee_link(tree, node).unwrap();
            assert_eq!(link.kind, CalleeLinkKind::Member(Some("a")));
            let span = tree.span(link.node);
            assert_eq!(&source[span.start as usize..span.end as usize], anchor);
            assert_eq!(tree.text(tree.inner(link.input), "name"), Some("root"));
        }
        for expression in ["root[key]", "root[1]", "root[`a`]"] {
            let (parsed, node) = arrow_body(&format!("() => {expression}"));
            let link = callee_link(&parsed.tree, node).unwrap();
            assert_eq!(link.kind, CalleeLinkKind::Member(None));
            assert_eq!(parsed.tree.text(link.input, "name"), Some("root"));
        }
        for expression in ["root", "flag ? root : other", "new root()"] {
            let (parsed, node) = arrow_body(&format!("() => {expression}"));
            assert!(callee_link(&parsed.tree, node).is_none(), "{expression}");
        }
    }

    #[test]
    fn import_meta_is_not_a_receiver_read() {
        assert!(!body_reads("() => import.meta.url"));
        assert!(!body_reads("() => ({ env: import.meta.env })"));
    }

    #[test]
    fn new_target_reads_are_not_receiver_reads() {
        // `() => new.target` at module scope does not parse; the factory shape is the valid form.
        let (parsed, body) = arrow_body("function factory() { return () => new.target }");
        assert!(parsed.parse_errors == 0);
        assert!(!uses_receiver(&parsed.tree, &parsed.scopes, body));
    }

    #[test]
    fn new_target_in_a_nested_function_binds_its_own() {
        // The ordinary function between the callback and the read binds its own `new.target`,
        // so the read does not depend on the callback's invocation.
        let source =
            "import { test } from 'vitest'; test('a', () => { function inner() { return new.target } return inner() })";
        let (parsed, body) = arrow_body(source);
        assert!(parsed.parse_errors == 0);
        assert!(!uses_receiver(&parsed.tree, &parsed.scopes, body));
    }

    #[test]
    fn this_and_arguments_remain_receiver_reads() {
        assert!(body_reads("() => this.value"));
        assert!(body_reads("() => arguments.length"));
    }

    /// A kept answer is the walk's answer for that root, whichever roots were asked first.
    #[test]
    fn kept_answers_match_a_fresh_walk_for_every_root() {
        let source = "const a = () => this.value;\n\
                      const b = () => { function own() { return this } return own };\n\
                      const c = () => arguments.length;\n\
                      const d = (arguments) => arguments;\n\
                      class E extends Object { f = this.g; static { this.h = 1 } [this.k]() { return super.m() } }\n\
                      const g = () => { const h = () => this.i; return h };\n";
        let parsed = parse(Path::new("a.test.ts"), source).expect("parses");
        let (tree, scopes) = (&parsed.tree, &parsed.scopes);
        let nodes: Vec<_> = tree.nodes().collect();
        let walked: Vec<_> = nodes
            .iter()
            .map(|&node| reads_receiver(tree, scopes, node))
            .collect();
        assert!(walked.contains(&true) && walked.contains(&false));
        for order in [nodes.clone(), nodes.iter().rev().copied().collect()] {
            for &node in &order {
                let index = nodes.iter().position(|&n| n == node).unwrap();
                assert_eq!(uses_receiver(tree, scopes, node), walked[index]);
                assert_eq!(uses_receiver(tree, scopes, node), walked[index]);
            }
        }
        assert_eq!(scopes.receivers.borrow().len(), nodes.len());
    }

    /// A root asked before is answered from what was kept, without walking its subtree again.
    #[test]
    fn a_kept_answer_is_not_walked_again() {
        let (parsed, body) = arrow_body("() => this.value");
        let (tree, scopes) = (&parsed.tree, &parsed.scopes);
        assert!(uses_receiver(tree, scopes, body));
        scopes.receivers.borrow_mut().insert(body, false);
        assert!(!uses_receiver(tree, scopes, body));
    }
}
