//! The owned syntax tree: ESTree nodes with parent links, addressed by [`NodeId`].

use serde_json::{Map, Value};
use std::collections::HashMap;

/// A node of a [`Tree`]. Ids follow source order: a node's id is greater than its parent's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(u32);

/// Byte offsets into the source, end exclusive.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Span {
    /// First byte.
    pub start: u32,
    /// One past the last byte.
    pub end: u32,
}

impl Span {
    /// Whether `other` lies within this span.
    pub fn contains(self, other: Span) -> bool {
        self.start <= other.start && other.end <= self.end
    }
}

/// A property of a node.
#[derive(Clone, Debug, PartialEq)]
pub enum Field {
    /// A child node.
    Node(NodeId),
    /// A list of fields: child nodes, `null` holes, or values.
    List(Vec<Field>),
    /// An object that is not a node (a template element's `value`, a regex's `pattern` and
    /// `flags`).
    Object(Vec<(Box<str>, Field)>),
    /// A string, number, boolean or `null`.
    Value(Value),
}

#[derive(Debug)]
struct Node {
    kind: Box<str>,
    span: Span,
    parent: Option<NodeId>,
    fields: Vec<(Box<str>, Field)>,
}

/// An ESTree syntax tree.
#[derive(Debug)]
pub struct Tree {
    nodes: Vec<Node>,
    /// Every node at each span, outermost first.
    at: HashMap<Span, Vec<NodeId>>,
    /// Actual single-wrapper inspections, independently of a caller's charged work.
    #[cfg(test)]
    pub(crate) wrapper_steps: std::cell::Cell<usize>,
}

const NULL: Field = Field::Value(Value::Null);

impl Tree {
    /// Owned syntax/index storage, measured by allocation capacity for a transient proof cache.
    pub(crate) fn proof_bytes(&self) -> usize {
        self.nodes.capacity() * std::mem::size_of::<Node>()
            + self
                .nodes
                .iter()
                .map(|node| node.kind.len() + fields_bytes(&node.fields))
                .sum::<usize>()
            + self.at.capacity() * std::mem::size_of::<(Span, Vec<NodeId>)>()
            + self
                .at
                .values()
                .map(|nodes| nodes.capacity() * std::mem::size_of::<NodeId>())
                .sum::<usize>()
    }
    /// Declaration syntax erased by TypeScript, with no runtime evaluation or module load.
    pub fn erased_declaration(&self, node: NodeId) -> bool {
        match self.kind(node) {
            "TSInterfaceDeclaration" | "TSTypeAliasDeclaration" | "TSDeclareFunction" => true,
            "VariableDeclaration"
            | "ClassDeclaration"
            | "TSEnumDeclaration"
            | "TSModuleDeclaration" => self.flag(node, "declare"),
            "ImportDeclaration" => self.text(node, "importKind") == Some("type"),
            "ExportAllDeclaration" => self.text(node, "exportKind") == Some("type"),
            "ExportNamedDeclaration" => {
                self.text(node, "exportKind") == Some("type")
                    || self
                        .child(node, "declaration")
                        .is_some_and(|declaration| self.erased_declaration(declaration))
                    || (self.child(node, "source").is_none() && {
                        let specifiers = self.list(node, "specifiers");
                        !specifiers.is_empty()
                            && specifiers.iter().all(|specifier| {
                                specifier.is_some_and(|specifier| {
                                    self.text(specifier, "exportKind") == Some("type")
                                })
                            })
                    })
            }
            "ExportDefaultDeclaration" => self
                .child(node, "declaration")
                .is_some_and(|declaration| self.erased_declaration(declaration)),
            _ => false,
        }
    }

    /// A local export with no declaration, specifiers or source. It declares nothing, evaluates
    /// nothing and loads nothing; TypeScript keeps it only as a module marker.
    pub fn empty_export(&self, node: NodeId) -> bool {
        self.kind(node) == "ExportNamedDeclaration"
            && self.child(node, "source").is_none()
            && self.child(node, "declaration").is_none()
            && self.list(node, "specifiers").is_empty()
    }

    /// The tree an ESTree JSON value spells, or `None` when the value is not a node.
    pub(super) fn from_json(mut value: Value) -> Option<Self> {
        restore_syntax_text(&mut value, "");
        let mut tree = Tree {
            nodes: Vec::new(),
            at: HashMap::new(),
            #[cfg(test)]
            wrapper_steps: std::cell::Cell::new(0),
        };
        let Value::Object(map) = value else {
            return None;
        };
        tree.node(map, None)?;
        Some(tree)
    }

    /// Adds the node `map` spells, under `parent`, and returns its id.
    fn node(&mut self, mut map: Map<String, Value>, parent: Option<NodeId>) -> Option<NodeId> {
        let Some(Value::String(kind)) = map.remove("type") else {
            return None;
        };
        let offset =
            |value: Option<Value>| value.and_then(|value| value.as_u64()).map(|n| n as u32);
        let span = Span {
            start: offset(map.remove("start"))?,
            end: offset(map.remove("end"))?,
        };
        let id = NodeId(self.nodes.len() as u32);
        self.nodes.push(Node {
            kind: kind.into(),
            span,
            parent,
            fields: Vec::new(),
        });
        self.at.entry(span).or_default().push(id);
        let fields = map
            .into_iter()
            .map(|(key, value)| (key.into_boxed_str(), self.field(value, id)))
            .collect();
        self.nodes[id.0 as usize].fields = fields;
        Some(id)
    }

    /// The field `value` spells, its nodes added under `parent`.
    fn field(&mut self, value: Value, parent: NodeId) -> Field {
        match value {
            Value::Array(items) => Field::List(
                items
                    .into_iter()
                    .map(|item| self.field(item, parent))
                    .collect(),
            ),
            Value::Object(map) if map.get("type").is_some_and(Value::is_string) => {
                match self.node(map, Some(parent)) {
                    Some(id) => Field::Node(id),
                    None => NULL,
                }
            }
            Value::Object(map) => Field::Object(
                map.into_iter()
                    .map(|(key, value)| (key.into_boxed_str(), self.field(value, parent)))
                    .collect(),
            ),
            other => Field::Value(other),
        }
    }

    /// The root node, the `Program`.
    pub fn root(&self) -> NodeId {
        NodeId(0)
    }

    /// Every node, in source order (parents before children).
    pub fn nodes(&self) -> impl Iterator<Item = NodeId> {
        (0..self.nodes.len() as u32).map(NodeId)
    }

    /// The nodes inside `id`, in source order: ids follow source order, so they are the ids after
    /// it up to the first one outside its span.
    pub fn descendants(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        let span = self.span(id);
        (id.0 + 1..self.nodes.len() as u32)
            .map(NodeId)
            .take_while(move |&node| span.contains(self.span(node)))
    }

    /// The node's ESTree `type`.
    pub fn kind(&self, id: NodeId) -> &str {
        &self.nodes[id.0 as usize].kind
    }

    /// The node's span.
    pub fn span(&self, id: NodeId) -> Span {
        self.nodes[id.0 as usize].span
    }

    /// The node holding this one, `None` for the root.
    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.nodes[id.0 as usize].parent
    }

    /// The nodes holding this one, innermost first.
    pub fn ancestors(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        std::iter::successors(self.parent(id), |&node| self.parent(node))
    }

    /// The node's fields, in serialization order.
    pub fn fields(&self, id: NodeId) -> &[(Box<str>, Field)] {
        &self.nodes[id.0 as usize].fields
    }

    /// The field named `key`.
    pub fn field_of(&self, id: NodeId, key: &str) -> &Field {
        self.fields(id)
            .iter()
            .find(|(name, _)| &**name == key)
            .map_or(&NULL, |(_, field)| field)
    }

    /// The child node in field `key`.
    pub fn child(&self, id: NodeId, key: &str) -> Option<NodeId> {
        match self.field_of(id, key) {
            Field::Node(child) => Some(*child),
            _ => None,
        }
    }

    /// The entries of list field `key`: a node, or `None` for a hole or a non-node.
    pub fn list(&self, id: NodeId, key: &str) -> Vec<Option<NodeId>> {
        self.list_entries(id, key).collect()
    }

    /// Iterates a list field in written order, including holes, without copying its slots.
    pub(crate) fn list_entries(
        &self,
        id: NodeId,
        key: &str,
    ) -> impl ExactSizeIterator<Item = Option<NodeId>> + '_ {
        let items = match self.field_of(id, key) {
            Field::List(items) => items.as_slice(),
            _ => &[],
        };
        items.iter().map(|item| match item {
            Field::Node(child) => Some(*child),
            _ => None,
        })
    }

    /// The string in field `key`. Literal values use [`super::text`]'s lossless encoding;
    /// syntax metadata and raw source retain ordinary Unicode text.
    pub fn text(&self, id: NodeId, key: &str) -> Option<&str> {
        match self.field_of(id, key) {
            Field::Value(Value::String(text)) => Some(text),
            _ => None,
        }
    }

    /// Whether field `key` is `true`.
    pub fn flag(&self, id: NodeId, key: &str) -> bool {
        matches!(self.field_of(id, key), Field::Value(Value::Bool(true)))
    }

    /// The outermost node at `span`.
    pub fn outermost(&self, span: Span) -> Option<NodeId> {
        self.at.get(&span).and_then(|nodes| nodes.first().copied())
    }

    /// The innermost node at `span` whose type is one of `kinds`.
    pub fn find(&self, span: Span, kinds: &[&str]) -> Option<NodeId> {
        self.at
            .get(&span)?
            .iter()
            .rev()
            .copied()
            .find(|&node| kinds.contains(&self.kind(node)))
    }

    /// The expression `id` evaluates to with parentheses and TypeScript-only wrappers removed.
    pub fn inner(&self, mut id: NodeId) -> NodeId {
        while let Some(inner) = self.wrapped_expression(id) {
            id = inner;
        }
        id
    }

    /// Strip the same wrappers while charging before inspecting each expression.
    pub(crate) fn inner_budgeted(&self, mut id: NodeId, left: &mut usize) -> Option<NodeId> {
        loop {
            *left = left.checked_sub(1)?;
            match self.wrapped_expression(id) {
                Some(inner) => id = inner,
                None => return Some(id),
            }
        }
    }

    /// The inner expression of one parenthesis or erased TypeScript wrapper.
    pub(crate) fn wrapped_expression(&self, id: NodeId) -> Option<NodeId> {
        #[cfg(test)]
        self.wrapper_steps.set(self.wrapper_steps.get() + 1);
        matches!(
            self.kind(id),
            "ParenthesizedExpression"
                | "TSAsExpression"
                | "TSSatisfiesExpression"
                | "TSNonNullExpression"
                | "TSTypeAssertion"
                | "TSInstantiationExpression"
        )
        .then(|| self.child(id, "expression"))
        .flatten()
    }

    /// The node `id` sits in, past parentheses and TypeScript-only wrappers.
    pub fn outer_parent(&self, id: NodeId) -> Option<NodeId> {
        self.ancestors(id).find(|&node| {
            !matches!(
                self.kind(node),
                "ParenthesizedExpression"
                    | "TSAsExpression"
                    | "TSSatisfiesExpression"
                    | "TSNonNullExpression"
                    | "TSTypeAssertion"
                    | "TSInstantiationExpression"
            )
        })
    }

    /// Whether the node is a function: a declaration, an expression or an arrow.
    pub fn is_function(&self, id: NodeId) -> bool {
        matches!(
            self.kind(id),
            "FunctionDeclaration" | "FunctionExpression" | "ArrowFunctionExpression"
        )
    }

    /// Read the body of a callback without async, generator, or parameter declarations.
    pub(crate) fn synchronous_body_without_parameters(&self, id: NodeId) -> Option<NodeId> {
        if self.flag(id, "async")
            || self.flag(id, "generator")
            || self.list_entries(id, "params").next().is_some()
        {
            return None;
        }
        self.child(id, "body")
    }
}

/// A node or metadata object's fields own their keys, container spines and scalar strings.
fn fields_bytes(fields: &Vec<(Box<str>, Field)>) -> usize {
    fields.capacity() * std::mem::size_of::<(Box<str>, Field)>()
        + fields
            .iter()
            .map(|(key, value)| key.len() + field_bytes(value))
            .sum::<usize>()
}

/// Arrays and objects are owned Field containers; JSON values here are scalars only.
fn field_bytes(field: &Field) -> usize {
    match field {
        Field::Node(_) => 0,
        Field::List(values) => {
            values.capacity() * std::mem::size_of::<Field>()
                + values.iter().map(field_bytes).sum::<usize>()
        }
        Field::Object(fields) => fields_bytes(fields),
        Field::Value(Value::String(text)) => text.capacity(),
        Field::Value(_) => 0,
    }
}

/// Only literal values and cooked template text are semantic strings. Oxc's raw source,
/// identifiers and metadata keep their original Unicode spelling after the JSON transport.
fn restore_syntax_text(value: &mut Value, key: &str) {
    match value {
        Value::String(text) if !matches!(key, "value" | "cooked") => {
            if let Some(std::borrow::Cow::Owned(decoded)) = super::text::to_utf8(text) {
                *text = decoded;
            }
        }
        Value::Array(items) => items
            .iter_mut()
            .for_each(|item| restore_syntax_text(item, key)),
        Value::Object(fields) => fields
            .iter_mut()
            .for_each(|(key, value)| restore_syntax_text(value, key)),
        _ => {}
    }
}
