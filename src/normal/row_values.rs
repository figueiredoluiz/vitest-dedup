//! Bounded primitive proofs shared by row binding, equality and title inputs.

use super::{Normalizer, Setting, Structure};
use crate::lang::limits::MAX_TEXT_BYTES;
use crate::lang::{Declaration, Field, Imported, NodeId, Parsed, Scalar, SymbolId};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Per-proof source and recursion bounds; failure never supplies a partial value.
const MAX_SOURCE_BYTES: usize = 512 * 1024;

/// Possible primitive results of the existing scalar proof, without inventing a value.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Kinds(u8);

impl Kinds {
    const UNDEFINED: Self = Self(1);
    const NULL: Self = Self(2);
    const BOOL: Self = Self(4);
    const NUMBER: Self = Self(8);
    const BIGINT: Self = Self(16);
    const STRING: Self = Self(32);
    const NUMERIC: Self = Self(Self::NUMBER.0 | Self::BIGINT.0);
    const ANY: Self = Self(63);

    /// Keep only kinds allowed by both recorded facts.
    fn intersect(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    /// Whether at least one primitive kind satisfies both facts.
    fn permits(self, other: Self) -> bool {
        self.intersect(other).0 != 0
    }

    /// Classify a recorded concrete value without performing another expression read.
    fn of(value: &Scalar) -> Self {
        match value {
            Scalar::Undefined => Self::UNDEFINED,
            Scalar::Null => Self::NULL,
            Scalar::Bool(_) => Self::BOOL,
            Scalar::Number(_) => Self::NUMBER,
            Scalar::BigInt(_) => Self::BIGINT,
            Scalar::String(_) => Self::STRING,
        }
    }
}

/// An exact deferred input origin exists only for a reached parent SymbolId in this source.
#[derive(Clone, Copy)]
struct Fact {
    kinds: Kinds,
    binding: Option<SymbolId>,
}

impl Fact {
    /// A derived result records kinds without claiming identity with an input value.
    fn result(kinds: Kinds) -> Self {
        Self {
            kinds,
            binding: None,
        }
    }
}

impl Default for Fact {
    /// Unproved kinds remain possible until an existing proof supplies a requirement.
    fn default() -> Self {
        Self::result(Kinds::ANY)
    }
}

/// Own literal keys use JavaScript's spelling for numbers, just as exact object forms do.
fn row_property_key(tree: &crate::lang::Tree, property: NodeId) -> Option<String> {
    if let Some(key) = crate::lang::property_name(tree, property) {
        return Some(key.into());
    }
    let key = tree.child(property, "key")?;
    match tree.field_of(key, "value") {
        Field::Value(serde_json::Value::Number(value)) => {
            Some(super::form::js_number(value.as_f64()?))
        }
        _ => None,
    }
}

/// A static own data property has no getter, method or computed-key evaluation.
fn own_data_property(tree: &crate::lang::Tree, property: NodeId) -> bool {
    tree.kind(property) == "Property"
        && !tree.flag(property, "computed")
        && !tree.flag(property, "method")
        && tree.text(property, "kind") == Some("init")
}

/// A borrowed module view; all identifiers still belong to that module's scopes.
#[derive(Clone, Copy)]
struct View<'a> {
    tree: &'a crate::lang::Tree,
    scopes: &'a crate::lang::Scopes,
}

/// Every reference is a static member read, without mutation, receiver execution or escape.
fn readonly_members(tree: &crate::lang::Tree, symbol: &crate::lang::Symbol) -> bool {
    !symbol.references.iter().any(|r| {
        let Some(id) = r.node else {
            return true;
        };
        let Some(member) = tree.parent(id) else {
            return true;
        };
        if r.write
            || tree.kind(member) != "MemberExpression"
            || tree.child(member, "object") != Some(id)
        {
            return true;
        }
        if tree.flag(member, "computed")
            && tree
                .child(member, "property")
                .is_none_or(|p| tree.kind(p) != "Literal")
        {
            return true;
        }
        let receiver = |mut head| loop {
            head = tree.inner(head);
            if head == member {
                return true;
            }
            if tree.kind(head) != "MemberExpression" {
                return false;
            }
            let Some(object) = tree.child(head, "object") else {
                return false;
            };
            head = object;
        };
        tree.ancestors(member).any(|a| match tree.kind(a) {
            "AssignmentExpression" | "ForOfStatement" | "ForInStatement" => tree
                .child(a, "left")
                .is_some_and(|l| tree.span(l).contains(tree.span(member))),
            "UpdateExpression" => tree
                .child(a, "argument")
                .is_some_and(|argument| tree.inner(argument) == member),
            "UnaryExpression" => {
                tree.text(a, "operator") == Some("delete")
                    && tree
                        .child(a, "argument")
                        .is_some_and(|argument| tree.inner(argument) == member)
            }
            "CallExpression" | "NewExpression" => tree.child(a, "callee").is_some_and(receiver),
            "TaggedTemplateExpression" => tree.child(a, "tag").is_some_and(receiver),
            _ => false,
        })
    })
}

/// One primitive read owns its work budget and import recursion set.
struct Reader<'a, 'proof> {
    setting: Setting<'a>,
    budget: usize,
    bytes: usize,
    /// Whether the text being read is supplied by a `const`, an import or a bound value, which
    /// every reader copies again; see [`MAX_TEXT_BYTES`].
    supplied: bool,
    /// The supplied text this read may still copy.
    text_left: usize,
    active: HashSet<(PathBuf, String)>,
    imports_safe: &'proof mut dyn FnMut() -> bool,
    /// Only bindings in this source can receive its supplied suite-row values.
    row_scopes: &'a crate::lang::Scopes,
    /// Only these parent callback bindings may receive frame values at this comparison.
    potential_row_bindings: &'a HashSet<SymbolId>,
    /// Potential-only reads complete both required operands after a missing value.
    record_potential: bool,
    /// Reached parent bindings absent from the current row map.
    missing_row_reads: usize,
    /// Necessary kinds for reached missing bindings; the 256 visits bound entries and lookups.
    requirements: HashMap<SymbolId, Kinds>,
    /// A required read failed independently of any newly reached parent binding.
    refused: bool,
}

impl Normalizer<'_> {
    /// Restrict deferred scalar reads to immutable bindings of the planned parent tables.
    pub(crate) fn potential_suite_rows(&mut self, parents: &[NodeId]) {
        self.potential_row_bindings.clear();
        for &function in parents {
            let Some(callee) = self
                .structure
                .suites
                .get(&function)
                .and_then(|&call| self.tree.child(call, "callee"))
            else {
                continue;
            };
            let (modifiers, count) = self.modifiers_with_row_limit(callee, None, 0);
            if count.is_none() && modifiers.rows.is_none() {
                continue;
            }
            for parameter in self.tree.list(function, "params").into_iter().flatten() {
                if self.tree.kind(parameter) == "Identifier" {
                    if let Some(symbol) = self.immutable_parameter(parameter) {
                        self.potential_row_bindings.insert(symbol);
                    }
                } else if self.tree.kind(parameter) == "ObjectPattern" {
                    for property in self
                        .tree
                        .list(parameter, "properties")
                        .into_iter()
                        .flatten()
                    {
                        if !own_data_property(self.tree, property) {
                            continue;
                        }
                        if let Some(binding) = self
                            .tree
                            .child(property, "value")
                            .filter(|&binding| self.tree.kind(binding) == "Identifier")
                        {
                            if let Some(symbol) = self.immutable_parameter(binding) {
                                self.potential_row_bindings.insert(symbol);
                            }
                        }
                    }
                }
            }
        }
    }

    /// Only recorded primitive row substitutions can stand for a literal data leaf.
    fn row_data_input(
        &self,
        node: NodeId,
        substitutions: &HashMap<SymbolId, String>,
    ) -> Option<String> {
        let tree = self.tree;
        let node = tree.inner(node);
        if tree.kind(node) != "Identifier" {
            return None;
        }
        let symbol = self.scopes.symbol_at(tree.span(node).start)?;
        let form = substitutions.get(&symbol)?;
        matches!(
            form.as_str(),
            "L<string>" | "L<number>" | "L<boolean>" | "L<null>" | "L<bigint>"
        )
        .then(|| form.clone())
    }

    /// Whole object payloads may vary; arrays retain cardinality and element-kind boundaries.
    pub(super) fn row_data_shape(
        &mut self,
        node: NodeId,
        substitutions: &HashMap<SymbolId, String>,
    ) -> Option<String> {
        let tree = self.tree;
        let node = tree.inner(node);
        match tree.kind(node) {
            "ObjectExpression" => Some("row-data<ObjectExpression>".into()),
            "ArrayExpression" => {
                let mut out = String::from("row-data<ArrayExpression>[");
                for element in tree.list(node, "elements") {
                    let element = element?;
                    if matches!(
                        tree.kind(tree.inner(element)),
                        "ObjectExpression" | "ArrayExpression"
                    ) {
                        out.push_str(&self.row_data_shape(element, substitutions)?);
                    } else if let Some(form) = self.row_data_input(element, substitutions) {
                        out.push_str(&form);
                    } else {
                        let scalar = self.row_scalar(element)?;
                        out.push_str(&self.scalar_form(&scalar, true)?);
                    }
                    out.push(',');
                }
                out.push(']');
                Some(out)
            }
            _ => None,
        }
    }

    /// A bounded composite contains only literal data; no getter, spread or coercion executes.
    pub(super) fn literal_row_data(
        &mut self,
        node: NodeId,
        substitutions: &HashMap<SymbolId, String>,
    ) -> bool {
        let tree = self.tree;
        let mut pending = vec![node];
        let mut work = 0;
        while let Some(node) = pending.pop() {
            work += 1;
            if work > 256 {
                return false;
            }
            let node = tree.inner(node);
            match tree.kind(node) {
                "ArrayExpression" => {
                    for element in tree.list(node, "elements") {
                        let Some(element) = element else { return false };
                        pending.push(element);
                    }
                }
                "ObjectExpression" => {
                    for property in tree.list(node, "properties").into_iter().flatten() {
                        if !own_data_property(tree, property)
                            || row_property_key(tree, property).is_none_or(|key| key == "__proto__")
                        {
                            return false;
                        }
                        let Some(value) = tree.child(property, "value") else {
                            return false;
                        };
                        pending.push(value);
                    }
                }
                "UnaryExpression" if self.row_scalar(node).is_some() => {
                    let Some(argument) = tree.child(node, "argument") else {
                        return false;
                    };
                    pending.push(argument);
                }
                "BinaryExpression" if self.row_scalar(node).is_some() => {
                    let Some(left) = tree.child(node, "left") else {
                        return false;
                    };
                    let Some(right) = tree.child(node, "right") else {
                        return false;
                    };
                    pending.extend([left, right]);
                }
                "Literal" | "TemplateLiteral" if self.row_scalar(node).is_some() => {}
                "Identifier" if self.row_data_input(node, substitutions).is_some() => {}
                _ => return false,
            }
            if pending.len() + work > 256 {
                return false;
            }
        }
        true
    }

    /// A row substitution cannot erase inputs an implicit invocation observer can still read.
    pub(super) fn row_callback_uses_receiver(&self, symbol: SymbolId) -> bool {
        let tree = self.tree;
        let Some(callback) = self
            .scopes
            .declaration_node(symbol)
            .and_then(|declaration| {
                tree.ancestors(declaration)
                    .find(|&node| tree.is_function(node))
            })
        else {
            return true;
        };
        tree.child(callback, "body")
            .is_none_or(|body| crate::lang::uses_receiver(tree, self.scopes, body))
    }

    /// Repeated reads can only observe own primitive data, never the cell's allocation identity.
    pub(super) fn readonly_row_data(&mut self, symbol: SymbolId, node: NodeId) -> bool {
        let tree = self.tree;
        let node = tree.inner(node);
        if tree.kind(node) == "ArrayExpression" {
            return self.readonly_array(symbol, node);
        }
        if tree.kind(node) != "ObjectExpression" || !self.literal_row_data(node, &HashMap::new()) {
            return false;
        }
        let symbol = self.scopes.symbol(symbol);
        if !readonly_members(tree, symbol) {
            return false;
        }
        let mut primitive = HashSet::new();
        for property in tree.list(node, "properties").into_iter().flatten() {
            let Some(key) = row_property_key(tree, property) else {
                return false;
            };
            if tree
                .child(property, "value")
                .is_some_and(|value| self.row_scalar(value).is_some())
            {
                primitive.insert(key);
            } else {
                primitive.remove(&key);
            }
        }
        symbol.references.iter().all(|reference| {
            reference
                .node
                .and_then(|read| tree.parent(read))
                .and_then(|member| crate::lang::member_name(tree, member))
                .is_some_and(|key| primitive.contains(key))
        })
    }

    /// Gives one fresh normalizer the enclosing suite invocation's proven primitive inputs.
    pub(crate) fn for_suite_values(mut self, values: HashMap<SymbolId, Scalar>) -> Self {
        self.row_values = values;
        self
    }

    /// Binds primitives and isolates readonly literal arrays without claiming their equality.
    pub(crate) fn suite_row_values(
        &mut self,
        function: NodeId,
        row: &super::Row,
    ) -> Option<(HashMap<SymbolId, Scalar>, bool)> {
        let tree = self.tree;
        if tree
            .child(function, "body")
            .is_none_or(|body| crate::lang::uses_receiver(tree, self.scopes, body))
        {
            return None;
        }
        let parameters = tree
            .list(function, "params")
            .into_iter()
            .collect::<Option<Vec<_>>>()?;
        let properties = match row {
            super::Row::Fields(p) | super::Row::Whole(_, Some(p)) => Some(p),
            _ => None,
        };
        let cells = match row {
            super::Row::Spread(cells) => cells.clone(),
            super::Row::Whole(_, Some(p)) | super::Row::Fields(p) => {
                p.iter().map(|(_, n)| *n).collect()
            }
            super::Row::Whole(node, None) => vec![*node],
        };
        let values = cells
            .iter()
            .map(|&n| self.row_scalar(n))
            .collect::<Vec<_>>();
        if cells
            .iter()
            .zip(&values)
            .any(|(&node, value)| value.is_none() && !self.primitive_array(node))
        {
            return None;
        }
        let mut bound = HashMap::new();
        let mut isolated = false;
        for (i, parameter) in parameters.into_iter().enumerate() {
            if tree.kind(parameter) == "Identifier" {
                if properties.is_some() {
                    return None;
                }
                let symbol = self.immutable_parameter(parameter)?;
                match values.get(i) {
                    Some(Some(value)) => {
                        bound.insert(symbol, value.clone());
                    }
                    Some(None) => {
                        if !self.readonly_array(symbol, cells[i]) {
                            return None;
                        }
                        isolated |= !self.scopes.symbol(symbol).references.is_empty();
                    }
                    None => {
                        bound.insert(symbol, Scalar::Undefined);
                    }
                }
            } else if i == 0 && tree.kind(parameter) == "ObjectPattern" {
                let fields = properties?;
                for property in tree.list(parameter, "properties").into_iter().flatten() {
                    if tree.kind(property) != "Property" || tree.flag(property, "computed") {
                        return None;
                    }
                    let key = crate::lang::property_name(tree, property)?;
                    if matches!(key, "__proto__" | "constructor" | "toString" | "valueOf") {
                        return None;
                    }
                    let binding = tree.child(property, "value")?;
                    if tree.kind(binding) != "Identifier" {
                        return None;
                    }
                    let symbol = self.immutable_parameter(binding)?;
                    let value = match fields.iter().rev().find(|(name, _)| name == key) {
                        Some((_, node)) => match self.row_scalar(*node) {
                            Some(value) => value,
                            None => {
                                if !self.readonly_array(symbol, *node) {
                                    return None;
                                }
                                isolated |= !self.scopes.symbol(symbol).references.is_empty();
                                continue;
                            }
                        },
                        None if super::rows::OBJECT_PROTOTYPE.contains(&key) => return None,
                        None => Scalar::Undefined,
                    };
                    bound.insert(symbol, value);
                }
            } else {
                return None;
            }
        }
        Some((bound, isolated))
    }

    /// A bounded array construction has no unknown reads, elisions, spreads or object aliases.
    fn primitive_array(&mut self, node: NodeId) -> bool {
        let tree = self.tree;
        let node = tree.inner(node);
        tree.kind(node) == "ArrayExpression"
            && tree.list(node, "elements").len() <= 256
            && tree
                .list(node, "elements")
                .into_iter()
                .all(|n| n.is_some_and(|n| self.row_scalar(n).is_some()))
    }

    /// A composite binding stays private and every use reads an own scalar index or length.
    fn readonly_array(&mut self, symbol: SymbolId, node: NodeId) -> bool {
        if !self.primitive_array(node) {
            return false;
        }
        let tree = self.tree;
        let node = tree.inner(node);
        let symbol = self.scopes.symbol(symbol);
        if !readonly_members(tree, symbol) {
            return false;
        }
        let length = tree.list(node, "elements").len();
        symbol.references.iter().all(|reference| {
            let member = tree
                .parent(reference.node.expect("readonly reference"))
                .expect("readonly member");
            let property = tree
                .child(member, "property")
                .expect("a member has a property");
            if crate::lang::member_name(tree, member) == Some("length") {
                return true;
            }
            if !tree.flag(member, "computed") {
                return false;
            }
            match tree.field_of(property, "value") {
                Field::Value(serde_json::Value::Number(n)) => n
                    .as_f64()
                    .is_some_and(|n| n >= 0.0 && n.fract() == 0.0 && n < length as f64),
                Field::Value(serde_json::Value::String(key)) => key
                    .parse::<usize>()
                    .is_ok_and(|i| i < length && i.to_string() == *key),
                _ => false,
            }
        })
    }

    /// Supplies typed primitive arguments while preserving the existing partial JSON field reads.
    /// A title refused on the file's major that renders under the Vitest 5 rules is recorded for
    /// [`Normalizer::take_unsupported_title`].
    pub(crate) fn render_table_title(
        &mut self,
        parsed: &Parsed,
        pattern: &str,
        row: &super::TableRow,
        whole: bool,
        mode: crate::framework::TitleMode,
    ) -> Option<String> {
        use crate::framework::Formatting;
        let formatting = self.setting.formatting;
        let title = self.render_table_title_as(parsed, pattern, row, whole, mode, formatting);
        if title.is_none()
            && formatting != Formatting::Vitest5
            && self
                .render_table_title_as(parsed, pattern, row, whole, mode, Formatting::Vitest5)
                .is_some()
        {
            self.unsupported_title = Some(formatting);
        }
        title
    }

    /// [`Self::render_table_title`] as `formatting` renders it.
    fn render_table_title_as(
        &mut self,
        parsed: &Parsed,
        pattern: &str,
        row: &super::TableRow,
        whole: bool,
        mode: crate::framework::TitleMode,
        formatting: crate::framework::Formatting,
    ) -> Option<String> {
        use crate::framework::TitleValue;
        let (arguments, fields) = super::titles::row(parsed, &row.value, whole);
        let mut arguments = arguments
            .into_iter()
            .map(|v| v.map(TitleValue::Json))
            .collect::<Vec<_>>();
        let mut fields = fields.map(|f| {
            f.into_iter()
                .map(|(k, v)| (k, TitleValue::Json(v)))
                .collect::<HashMap<_, _>>()
        });
        let tree = self.tree;
        let scalar_whole = whole
            && matches!(&row.value,super::Row::Whole(node,_) if tree.kind(tree.inner(*node))!="ArrayExpression");
        let cells = match &row.value {
            super::Row::Spread(cells) => cells.iter().copied().map(Some).collect(),
            super::Row::Whole(node, _) if tree.kind(tree.inner(*node)) == "ArrayExpression" => tree
                .list(tree.inner(*node), "elements")
                .into_iter()
                .collect(),
            super::Row::Whole(node, _) => vec![Some(*node)],
            super::Row::Fields(_) => Vec::new(),
        };
        for (i, node) in cells.into_iter().enumerate() {
            let value = match node {
                Some(node) => self.row_scalar(node),
                None => Some(Scalar::Undefined),
            };
            if let Some(value) = value {
                if scalar_whole && matches!(value, Scalar::Null | Scalar::Undefined) {
                    // Vitest 3 leaves every directive literal for a nullish `test.for` item; 4 and
                    // 5 render as with no argument. Only a file proved to run 4 or 5 is rendered;
                    // a title without `%` or `$` reads the same on every major.
                    if pattern.contains(['%', '$'])
                        && !matches!(
                            formatting,
                            crate::framework::Formatting::Vitest4
                                | crate::framework::Formatting::Vitest5
                        )
                    {
                        return None;
                    }
                    arguments.clear();
                    continue;
                }
                if let Some(argument) = arguments.get_mut(i) {
                    *argument = Some(TitleValue::Scalar(value));
                }
            }
        }
        let properties = match &row.value {
            super::Row::Fields(p) | super::Row::Whole(_, Some(p)) => Some(p),
            _ => None,
        };
        if let Some(properties) = properties {
            let fields = fields.get_or_insert_with(HashMap::new);
            let mut resolved = HashMap::new();
            for (key, node) in properties {
                resolved.insert(key, self.row_scalar(*node));
            }
            for (key, value) in resolved {
                if let Some(value) = value {
                    fields.insert(key.clone(), TitleValue::Scalar(value));
                }
            }
        }
        (self.setting.dialect.render_values)(
            pattern,
            &arguments,
            fields.as_ref(),
            row.index,
            mode,
            formatting,
        )
    }

    /// Proves a primitive without evaluating arbitrary expressions or mutable objects.
    pub(crate) fn row_scalar(&mut self, node: NodeId) -> Option<Scalar> {
        self.row_scalar_outcome(node, false).0
    }

    /// Whether row bindings could still complete this existing primitive proof.
    pub(crate) fn row_scalar_potential(&mut self, node: NodeId) -> bool {
        let (value, missing_row_binding) = self.row_scalar_outcome(node, true);
        value.is_some() || missing_row_binding
    }

    /// Preserve the value result while recording a reached, unsupplied local binding.
    fn row_scalar_outcome(
        &mut self,
        node: NodeId,
        record_potential: bool,
    ) -> (Option<Scalar>, bool) {
        if self.structure.direct_eval {
            return (None, false);
        }
        let mut imports_safe = || {
            *self.scalar_imports_safe.get_or_insert_with(|| {
                let mut visited = HashSet::new();
                let mut bytes = 0;
                !self.structure.setup_access
                    && safe_graph(self.path, self.tree, self.setting, &mut visited, &mut bytes)
            })
        };
        let parsed = View {
            tree: self.tree,
            scopes: self.scopes,
        };
        let mut reader = Reader {
            setting: self.setting,
            budget: 256,
            bytes: 0,
            supplied: false,
            text_left: MAX_TEXT_BYTES,
            active: HashSet::new(),
            imports_safe: &mut imports_safe,
            row_scopes: self.scopes,
            potential_row_bindings: &self.potential_row_bindings,
            record_potential,
            missing_row_reads: 0,
            requirements: HashMap::new(),
            refused: false,
        };
        let value = reader.read(parsed, self.path, node, &self.row_values);
        (value, reader.missing_row_reads > 0 && !reader.refused)
    }

    /// Writes the proven value using the ordinary literal/type normal forms.
    pub(crate) fn scalar_form(&self, scalar: &Scalar, structural: bool) -> Option<String> {
        if structural && matches!(scalar, Scalar::String(_)) {
            return Some("L<string>".into());
        }
        let source = format!("({});", scalar.source());
        let parsed = crate::lang::parse(self.path, &source).ok()?;
        let statement = parsed
            .tree
            .list(parsed.tree.root(), "body")
            .first()
            .copied()??;
        let expression = parsed.tree.child(statement, "expression")?;
        let structure = Structure::default();
        let mut normalizer = Normalizer::new(self.path, &parsed, self.setting, &structure);
        Some(if structural {
            normalizer.shape(expression, HashMap::new(), false)
        } else {
            normalizer.of(expression)
        })
    }
}

/// Every eagerly loaded project dependency must be free of framework setup capability.
fn safe_graph(
    path: &Path,
    tree: &crate::lang::Tree,
    setting: Setting,
    visited: &mut HashSet<PathBuf>,
    bytes: &mut usize,
) -> bool {
    // Vitest exposes mutable module objects. Without a namespace escape proof, even a named
    // const import can be replaced through a sibling namespace or dynamic import.
    if tree.nodes().any(|node| match tree.kind(node) {
        "ImportExpression" => true,
        "ImportNamespaceSpecifier" => tree
            .parent(node)
            .is_none_or(|import| tree.text(import, "importKind") != Some("type")),
        "ExportNamespaceSpecifier" => true,
        "ExportAllDeclaration" => {
            tree.child(node, "exported").is_some() && tree.text(node, "exportKind") != Some("type")
        }
        _ => false,
    }) {
        return false;
    }
    if !visited.insert(path.to_owned()) {
        return true;
    }
    if visited.len() > 32 {
        return false;
    }
    for statement in tree.list(tree.root(), "body").into_iter().flatten() {
        if !matches!(
            tree.kind(statement),
            "ImportDeclaration" | "ExportNamedDeclaration" | "ExportAllDeclaration"
        ) || tree.text(statement, "importKind") == Some("type")
            || tree.text(statement, "exportKind") == Some("type")
        {
            continue;
        }
        let Some(specifier) = tree
            .child(statement, "source")
            .and_then(|n| tree.text(n, "value"))
        else {
            continue;
        };
        if setting.dialect.is_api_module(specifier) {
            continue;
        }
        let Some(file) = setting
            .exports
            .sources
            .resolve(path, specifier, setting.root)
        else {
            return false;
        };
        if visited.contains(&file) {
            continue;
        }
        let Some(source) = setting.exports.sources.read(&file) else {
            return false;
        };
        *bytes = bytes.saturating_add(source.len());
        if *bytes > MAX_SOURCE_BYTES {
            return false;
        }
        let Ok(parsed) = crate::lang::parse(&file, &source) else {
            return false;
        };
        if crate::inventory::direct_eval(&parsed)
            || crate::inventory::setup_access(
                &parsed,
                crate::inventory::Setting {
                    dialect: setting.dialect,
                    globals: false,
                    root: setting.root,
                    major: setting.formatting,
                },
            )
            || !safe_graph(&file, &parsed.tree, setting, visited, bytes)
        {
            return false;
        }
    }
    true
}

impl Reader<'_, '_> {
    /// Refresh a deferred input's kinds after requirements recorded by later operands.
    fn kinds(&self, fact: Fact) -> Kinds {
        fact.kinds.intersect(
            fact.binding
                .and_then(|id| self.requirements.get(&id).copied())
                .unwrap_or(Kinds::ANY),
        )
    }

    /// Record a necessary existing operand requirement on the identical resolved input only.
    fn require(&mut self, fact: Fact, allowed: Kinds) -> bool {
        let possible = self.kinds(fact).intersect(allowed);
        if possible.0 == 0 {
            self.refused |= self.record_potential;
            return false;
        }
        if self.record_potential {
            if let Some(binding) = fact.binding {
                self.requirements.insert(binding, possible);
            }
        }
        true
    }

    /// A local requirement cannot be repaired by supplying a missing parent value.
    fn refuse<T>(&mut self) -> Option<T> {
        self.refused |= self.record_potential;
        None
    }

    /// Record a refusal independently of a missing value while preserving the ordinary result.
    fn read(
        &mut self,
        parsed: View<'_>,
        path: &Path,
        node: NodeId,
        bound: &HashMap<SymbolId, Scalar>,
    ) -> Option<Scalar> {
        self.read_fact(parsed, path, node, bound).0
    }

    /// Emit a result-kind fact from the same bounded proof that supplies the concrete value.
    fn read_fact(
        &mut self,
        parsed: View<'_>,
        path: &Path,
        node: NodeId,
        bound: &HashMap<SymbolId, Scalar>,
    ) -> (Option<Scalar>, Fact) {
        let missing = self.missing_row_reads;
        let mut kind = Fact::default();
        let value = self.read_value(parsed, path, node, bound, &mut kind);
        if self.record_potential && value.is_none() && self.missing_row_reads == missing {
            self.refused = true;
        }
        let kind = value
            .as_ref()
            .map(|v| Fact::result(Kinds::of(v)))
            .unwrap_or(kind);
        (value, kind)
    }

    /// Read both binary operand proofs in potential mode, retaining the numeric constraint.
    fn binary_operands(
        &mut self,
        parsed: View<'_>,
        path: &Path,
        node: NodeId,
        bound: &HashMap<SymbolId, Scalar>,
        numbers: bool,
        kind: &mut Fact,
    ) -> Option<(Scalar, Scalar)> {
        let (left, left_kind) =
            self.read_fact(parsed, path, parsed.tree.child(node, "left")?, bound);
        if numbers && !self.require(left_kind, Kinds::NUMBER) {
            return None;
        }
        if left.is_none() && (!self.record_potential || self.refused) {
            return None;
        }
        let (right, right_kind) =
            self.read_fact(parsed, path, parsed.tree.child(node, "right")?, bound);
        if numbers && !self.require(right_kind, Kinds::NUMBER) {
            return None;
        }
        if !numbers {
            // Both operands have run: a later read can constrain an earlier alias of itself.
            let left_string = self.kinds(left_kind).permits(Kinds::STRING);
            let right_string = self.kinds(right_kind).permits(Kinds::STRING);
            if !left_string && !right_string {
                return self.refuse();
            }
            if (!right_string && !self.require(left_kind, Kinds::STRING))
                || (!left_string && !self.require(right_kind, Kinds::STRING))
            {
                return None;
            }
        }
        *kind = Fact::result(if numbers {
            Kinds::NUMBER
        } else {
            Kinds::STRING
        });
        Some((left?, right?))
    }

    /// Reads only primitive constructions, immutable constants and disciplined own-member reads.
    fn read_value(
        &mut self,
        parsed: View<'_>,
        path: &Path,
        node: NodeId,
        bound: &HashMap<SymbolId, Scalar>,
        kind: &mut Fact,
    ) -> Option<Scalar> {
        if self.budget == 0 {
            return None;
        }
        self.budget -= 1;
        let tree = parsed.tree;
        let node = tree.inner(node);
        let result = match tree.kind(node) {
            "Literal" => {
                if let Some(bigint) = tree.text(node, "bigint") {
                    if bigint.is_empty() || !bigint.bytes().all(|b| b.is_ascii_digit()) {
                        return None;
                    }
                    let digits = bigint.trim_start_matches('0');
                    Scalar::BigInt(if digits.is_empty() { "0" } else { digits }.into())
                } else {
                    match tree.field_of(node, "value") {
                        Field::Value(serde_json::Value::String(v)) => {
                            self.spend(v.len())?;
                            Scalar::String(v.clone())
                        }
                        Field::Value(serde_json::Value::Bool(v)) => Scalar::Bool(*v),
                        Field::Value(serde_json::Value::Number(v)) => Scalar::Number(v.as_f64()?),
                        Field::Value(serde_json::Value::Null)
                            if tree.text(node, "raw") == Some("null") =>
                        {
                            Scalar::Null
                        }
                        _ => return None,
                    }
                }
            }
            "Identifier" => {
                let Some(symbol) = parsed.scopes.symbol_at(tree.span(node).start) else {
                    return match tree.text(node, "name")? {
                        "undefined" => Some(Scalar::Undefined),
                        "NaN" => Some(Scalar::Number(f64::NAN)),
                        "Infinity" => Some(Scalar::Number(f64::INFINITY)),
                        _ => None,
                    };
                };
                if let Some(value) = bound.get(&symbol) {
                    if let Scalar::String(text) = value {
                        self.text_left = self.text_left.checked_sub(text.len())?;
                    }
                    return Some(value.clone());
                }
                if std::ptr::eq(parsed.scopes, self.row_scopes)
                    && self.potential_row_bindings.contains(&symbol)
                {
                    self.missing_row_reads += 1;
                    *kind = Fact {
                        kinds: Kinds::ANY,
                        binding: Some(symbol),
                    };
                }
                self.binding(parsed, path, symbol, Some(node), bound, kind)?
            }
            "UnaryExpression"
                if matches!(tree.text(node, "operator"), Some("void" | "+" | "-")) =>
            {
                let (value, argument_kind) =
                    self.read_fact(parsed, path, tree.child(node, "argument")?, bound);
                let operator = tree.text(node, "operator")?;
                *kind = Fact::result(match operator {
                    "void" => Kinds::UNDEFINED,
                    "+" if self.require(argument_kind, Kinds::NUMBER) => Kinds::NUMBER,
                    "-" if self.require(argument_kind, Kinds::NUMERIC) => {
                        self.kinds(argument_kind).intersect(Kinds::NUMERIC)
                    }
                    _ => return self.refuse(),
                });
                let value = value?;
                match (tree.text(node, "operator")?, value) {
                    ("void", _) => Scalar::Undefined,
                    ("+", Scalar::Number(v)) => Scalar::Number(v),
                    ("-", Scalar::Number(v)) => Scalar::Number(-v),
                    ("-", Scalar::BigInt(v)) => Scalar::BigInt(if v == "0" {
                        v
                    } else if let Some(n) = v.strip_prefix('-') {
                        n.to_owned()
                    } else {
                        format!("-{v}")
                    }),
                    _ => return None,
                }
            }
            "BinaryExpression" if tree.text(node, "operator") == Some("/") => {
                let (Scalar::Number(left), Scalar::Number(right)) =
                    self.binary_operands(parsed, path, node, bound, true, kind)?
                else {
                    return None;
                };
                Scalar::Number(left / right)
            }
            "BinaryExpression" if tree.text(node, "operator") == Some("+") => {
                let (left, right) = self.binary_operands(parsed, path, node, bound, false, kind)?;
                if !matches!(left, Scalar::String(_)) && !matches!(right, Scalar::String(_)) {
                    return None;
                }
                let text = |value: Scalar| match value {
                    Scalar::String(value) | Scalar::BigInt(value) => value,
                    Scalar::Number(0.0) => "0".into(),
                    value => value.source(),
                };
                Scalar::String(crate::lang::text::canonical(format!(
                    "{}{}",
                    text(left),
                    text(right)
                )))
            }
            "TemplateLiteral" if tree.list(node, "expressions").is_empty() => {
                let quasi = tree.list(node, "quasis").first().copied()??;
                let Field::Object(fields) = tree.field_of(quasi, "value") else {
                    return None;
                };
                let text = fields
                    .iter()
                    .find_map(|(key, value)| match (&**key, value) {
                        ("cooked", Field::Value(serde_json::Value::String(text))) => Some(text),
                        _ => None,
                    })?;
                self.spend(text.len())?;
                Scalar::String(text.clone())
            }
            "MemberExpression" => self.member(parsed, path, node, bound, kind)?,
            _ => return None,
        };
        match &result {
            Scalar::String(text) if text.len() > 65_536 => None,
            _ => Some(result),
        }
    }

    /// Spends `bytes` of string text when what is read is supplied text.
    fn spend(&mut self, bytes: usize) -> Option<()> {
        if self.supplied {
            self.text_left = self.text_left.checked_sub(bytes)?;
        }
        Some(())
    }

    /// Runs `read` over text a `const` or an import supplies.
    fn supplying<T>(&mut self, read: impl FnOnce(&mut Self) -> T) -> T {
        let outer = std::mem::replace(&mut self.supplied, true);
        let value = read(self);
        self.supplied = outer;
        value
    }

    /// A const read must be after initialization and cannot cross a switch-case declaration.
    fn binding(
        &mut self,
        parsed: View<'_>,
        path: &Path,
        symbol: SymbolId,
        at: Option<NodeId>,
        bound: &HashMap<SymbolId, Scalar>,
        kind: &mut Fact,
    ) -> Option<Scalar> {
        let tree = parsed.tree;
        crate::lang::proof::unwritten(parsed.scopes, symbol)?;
        let symbol = parsed.scopes.symbol(symbol);
        match &symbol.declaration {
            Declaration::Variable(declaration) => {
                let parent = tree.parent(*declaration)?;
                if tree.text(parent, "kind") != Some("const")
                    || tree.flag(parent, "declare")
                    || tree.kind(tree.child(*declaration, "id")?) != "Identifier"
                {
                    return None;
                }
                if let Some(at) = at {
                    if tree.span(*declaration).end > tree.span(at).start {
                        return None;
                    }
                    let case = |node| tree.ancestors(node).find(|&p| tree.kind(p) == "SwitchCase");
                    if case(*declaration).is_some() && case(*declaration) != case(at) {
                        return None;
                    }
                }
                let init = tree.child(*declaration, "init")?;
                let (value, result_kind) =
                    self.supplying(|reader| reader.read_fact(parsed, path, init, bound));
                *kind = result_kind;
                value
            }
            Declaration::Import {
                import,
                specifier,
                imported,
            } if (self.imports_safe)() => {
                if tree.text(*import, "importKind") == Some("type")
                    || tree.text(*specifier, "importKind") == Some("type")
                {
                    return None;
                }
                let name = match imported {
                    Imported::Named(n) => n.as_str(),
                    Imported::Default => "default",
                    Imported::Namespace => return None,
                };
                let source = tree.text(tree.child(*import, "source")?, "value")?;
                let file = self
                    .setting
                    .exports
                    .sources
                    .resolve(path, source, self.setting.root)?;
                self.supplying(|reader| reader.exported(&file, name))
            }
            _ => None,
        }
    }

    /// Primitive keys have no user-defined conversion; unknown keys cannot identify an own value.
    fn member_key(
        &mut self,
        parsed: View<'_>,
        path: &Path,
        member: NodeId,
        bound: &HashMap<SymbolId, Scalar>,
    ) -> Option<String> {
        let tree = parsed.tree;
        let property = tree.child(member, "property")?;
        if !tree.flag(member, "computed") {
            return tree.text(property, "name").map(str::to_owned);
        }
        match self.read(parsed, path, property, bound)? {
            Scalar::String(value) => Some(value),
            Scalar::Number(value) => Some(super::form::js_number(value)),
            _ => None,
        }
    }

    /// Keep missing cells deferred only while no independent refusal has been recorded.
    fn member_cell(
        &mut self,
        parsed: View<'_>,
        path: &Path,
        node: NodeId,
        bound: &HashMap<SymbolId, Scalar>,
    ) -> Option<(Option<Scalar>, Fact)> {
        let (value, kind) = self.supplying(|reader| reader.read_fact(parsed, path, node, bound));
        if value.is_none() && (!self.record_potential || self.refused) {
            return None;
        }
        Some((value, kind))
    }

    /// Static own primitive reads require a literal collection with no mutation or escape route.
    fn member(
        &mut self,
        parsed: View<'_>,
        path: &Path,
        node: NodeId,
        bound: &HashMap<SymbolId, Scalar>,
        kind: &mut Fact,
    ) -> Option<Scalar> {
        let tree = parsed.tree;
        let object = tree.inner(tree.child(node, "object")?);
        if tree.kind(object) != "Identifier" {
            return None;
        }
        let symbol = parsed
            .scopes
            .symbol(parsed.scopes.symbol_at(tree.span(object).start)?);
        let Declaration::Variable(decl) = symbol.declaration else {
            return None;
        };
        let parent = tree.parent(decl)?;
        if tree.text(parent, "kind") != Some("const")
            || tree.flag(parent, "declare")
            || tree.kind(tree.child(decl, "id")?) != "Identifier"
            || tree.span(decl).end > tree.span(node).start
        {
            return None;
        }
        if tree
            .ancestors(decl)
            .any(|node| tree.kind(node) == "ExportNamedDeclaration")
        {
            return None;
        }
        let case = |node| tree.ancestors(node).find(|&p| tree.kind(p) == "SwitchCase");
        if case(decl).is_some() && case(decl) != case(node) {
            return None;
        }
        let init = tree.inner(tree.child(decl, "init")?);
        if !readonly_members(tree, symbol) {
            return None;
        }
        let key = self.member_key(parsed, path, node, bound)?;
        let mut selected = None;
        let mut selected_kind = Fact::default();
        let mut own = HashSet::new();
        let mut incomplete = false;
        match tree.kind(init) {
            "ObjectExpression" => {
                for property in tree.list(init, "properties").into_iter().flatten() {
                    if !own_data_property(tree, property) {
                        return self.refuse();
                    }
                    let Some(name) = row_property_key(tree, property) else {
                        return self.refuse();
                    };
                    if matches!(name.as_str(), "__proto__" | "toString" | "valueOf") {
                        return self.refuse();
                    }
                    let value_node = tree.child(property, "value")?;
                    let (value, value_kind) = self.member_cell(parsed, path, value_node, bound)?;
                    incomplete |= value.is_none();
                    if name == key {
                        selected = value;
                        selected_kind = value_kind;
                    }
                    own.insert(name);
                }
            }
            "ArrayExpression" => {
                let elements = tree.list(init, "elements");
                for (index, element) in elements.iter().enumerate() {
                    let Some(value_node) = *element else {
                        return self.refuse();
                    };
                    let (value, value_kind) = self.member_cell(parsed, path, value_node, bound)?;
                    incomplete |= value.is_none();
                    let name = index.to_string();
                    if name == key {
                        selected = value;
                        selected_kind = value_kind;
                    }
                    own.insert(name);
                }
                if key == "length" {
                    selected = Some(Scalar::Number(elements.len() as f64));
                    selected_kind = Fact::result(Kinds::NUMBER);
                }
                own.insert("length".to_owned());
            }
            _ => return None,
        }
        for reference in &symbol.references {
            let member = tree.parent(reference.node?)?;
            let Some(key) = self.member_key(parsed, path, member, bound) else {
                return self.refuse();
            };
            if !own.contains(&key) {
                return self.refuse();
            }
        }
        *kind = selected_kind;
        if incomplete {
            None
        } else {
            selected
        }
    }

    /// Cached named export values never borrow node identifiers from a different parsed tree.
    fn exported(&mut self, file: &Path, name: &str) -> Option<Scalar> {
        let key = (file.to_owned(), name.to_owned());
        if let Some(value) = self.setting.exports.values.borrow().get(&key) {
            if let Some(Scalar::String(text)) = value {
                self.spend(text.len())?;
            }
            return value.clone();
        }
        if self.active.len() >= 16 || !self.active.insert(key.clone()) {
            return None;
        }
        let confined = crate::lang::confinement_refusals();
        let result = self.export_uncached(file, name);
        self.active.remove(&key);
        if result.is_some() && crate::lang::confinement_refusals() == confined {
            self.setting
                .exports
                .values
                .borrow_mut()
                .insert(key, result.clone());
        }
        result
    }

    /// Follows explicit runtime exports and local aliases, refusing star ambiguity and TS erasure.
    fn export_uncached(&mut self, file: &Path, name: &str) -> Option<Scalar> {
        let source = self.setting.exports.sources.read(file)?;
        self.bytes = self.bytes.saturating_add(source.len());
        if self.bytes > MAX_SOURCE_BYTES {
            return None;
        }
        let parsed = crate::lang::parse(file, &source).ok()?;
        let view = View {
            tree: &parsed.tree,
            scopes: &parsed.scopes,
        };
        let tree = &parsed.tree;
        for statement in tree.list(tree.root(), "body").into_iter().flatten() {
            if tree.kind(statement) == "ExportDefaultDeclaration" && name == "default" {
                return self.read(
                    view,
                    file,
                    tree.child(statement, "declaration")?,
                    &HashMap::new(),
                );
            }
            if tree.kind(statement) != "ExportNamedDeclaration"
                || tree.text(statement, "exportKind") == Some("type")
            {
                continue;
            }
            for specifier in tree.list(statement, "specifiers").into_iter().flatten() {
                if tree.text(specifier, "exportKind") == Some("type")
                    || crate::lang::export_name(tree, tree.child(specifier, "exported")?) != name
                {
                    continue;
                }
                let local = crate::lang::export_name(tree, tree.child(specifier, "local")?);
                if let Some(source) = tree
                    .child(statement, "source")
                    .and_then(|s| tree.text(s, "value"))
                {
                    let next =
                        self.setting
                            .exports
                            .sources
                            .resolve(file, source, self.setting.root)?;
                    return self.exported(&next, &local);
                }
                return self.binding(
                    view,
                    file,
                    parsed.scopes.top_level(&local)?,
                    None,
                    &HashMap::new(),
                    &mut Fact::default(),
                );
            }
            if let Some(declaration) = tree.child(statement, "declaration") {
                for declarator in tree.list(declaration, "declarations").into_iter().flatten() {
                    let id = tree.child(declarator, "id")?;
                    if tree.kind(id) == "Identifier" && tree.text(id, "name") == Some(name) {
                        return self.binding(
                            view,
                            file,
                            parsed.scopes.symbol_at(tree.span(id).start)?,
                            None,
                            &HashMap::new(),
                            &mut Fact::default(),
                        );
                    }
                }
            }
        }
        None
    }
}
