//! Chain members, options and table rows: what of a registration besides its callback changes what
//! a test checks.

use super::{form, Normalizer};
use crate::framework::{Chain, TableRows};
use crate::lang::{proof, property_name, NodeId, Scalar, SymbolId};
use serde_json::Value;
use std::collections::HashMap;

/// One row of a table the file spells out.
#[derive(Clone, Debug)]
pub enum Row {
    /// Cells spread into the callback's parameters.
    Spread(Vec<NodeId>),
    /// One value passed whole, with its properties when it is an object literal that spells them
    /// all statically.
    Whole(NodeId, Option<Vec<(String, NodeId)>>),
    /// An object row assembled from a proven tagged-table header and interpolation cells.
    Fields(Vec<(String, NodeId)>),
}

/// A present table element and its index in the written array, counting outer elisions.
#[derive(Clone, Debug)]
pub struct TableRow {
    /// The array index used by title formatting and row ordering.
    pub index: usize,
    /// The callback inputs represented by this element.
    pub value: Row,
}

/// A proved table either supplies its rows or exceeds the caller's remaining allowance.
enum TableRead {
    Rows(Vec<TableRow>),
    OverLimit(usize),
}

/// What a registration's options say about whether it is expected to fail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Expected {
    /// Nothing written makes it an expected failure.
    Pass,
    /// A literal `fails: true`.
    Failure,
    /// The options cannot be read for it: a spread, a computed key, a `fails` that is not a
    /// boolean literal, or options passed as a value. Vitest may run it as an expected failure.
    Unknown,
}

/// How a registration determines its number of additional body invocations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RepeatCount {
    /// No explicit count survives; the runner supplies its configured default.
    ProjectDefault,
    /// A nonnegative count that JavaScript represents exactly.
    Fixed(u64),
    /// Project code may set the count to a value the analyzer cannot prove.
    Unknown,
}

impl RepeatCount {
    /// Interpret the last property written before the runner merges the options. Runner
    /// versions differ on whether an undefined value overrides an inherited suite count.
    fn from_scalar(value: Option<Scalar>, inherited: Self) -> Self {
        match value {
            Some(Scalar::Null) => Self::ProjectDefault,
            Some(Scalar::Undefined) if inherited == Self::ProjectDefault => Self::ProjectDefault,
            Some(Scalar::Number(n))
                if (0.0..=9_007_199_254_740_991.0).contains(&n) && n.fract() == 0.0 =>
            {
                Self::Fixed(n as u64)
            }
            _ => Self::Unknown,
        }
    }
}

/// What a registration's callee chain says beyond scheduling.
#[derive(Clone, Debug, Default)]
pub struct Modifiers {
    /// The chain with scheduling members dropped: root identity, members that change what is
    /// checked, and the normal form of their arguments (tables as `(rows)`).
    pub chain: String,
    /// [`Modifiers::chain`] without the table member and its rows: what a row whose every
    /// parameter is bound is, written out as its own test.
    pub untabled: String,
    /// Whether the outcome is inverted (an expected failure), kept apart so the options form can
    /// set it too.
    pub fails: bool,
    /// The rows of a table the chain carries, when the file spells it out.
    pub rows: Option<Vec<TableRow>>,
    /// The proven literal-array source and whether its array rows spread their cells.
    /// Retained by count-only reads so bounded consumers can inspect one row at a time.
    pub array_rows: Option<(NodeId, bool)>,
    /// Whether the proved table supplies named fields from a tagged template.
    pub tagged_fields: bool,
    /// Validated tagged header keys, retained even when row payloads exceed the allowance.
    pub tagged_headers: Vec<String>,
    /// Whether those rows reach the callback whole.
    pub whole_rows: bool,
    /// Whether the chain keeps the test from running (`skip`, `todo`), the way a report marks a
    /// participant inert.
    pub inert: bool,
    /// Whether a condition on the callee chain may disable the registration.
    pub conditional_may_skip: bool,
    /// Whether the chain focuses the test (`only`), which overrides its own `skip` or `todo`.
    pub focus: bool,
}

impl Modifiers {
    /// Retain the table proof separately from the outcome of materializing its rows.
    fn set_table(&mut self, table: TableRead, whole: bool, over_limit: &mut Option<usize>) {
        self.whole_rows = whole;
        match table {
            TableRead::Rows(rows) => self.rows = Some(rows),
            TableRead::OverLimit(count) => *over_limit = Some(count),
        }
    }
}

/// Whether a chain member changes only how a test is scheduled.
fn scheduling(meaning: Option<Chain>) -> bool {
    matches!(
        meaning,
        Some(
            Chain::Skip
                | Chain::Focus
                | Chain::Todo
                | Chain::Concurrent
                | Chain::Sequential
                | Chain::Shuffle
        )
    )
}

/// What `Object.prototype` holds, which a destructured key an object literal lacks reads.
pub(super) const OBJECT_PROTOTYPE: [&str; 12] = [
    "constructor",
    "hasOwnProperty",
    "isPrototypeOf",
    "propertyIsEnumerable",
    "toLocaleString",
    "toString",
    "valueOf",
    "__proto__",
    "__defineGetter__",
    "__defineSetter__",
    "__lookupGetter__",
    "__lookupSetter__",
];

impl Normalizer<'_> {
    /// The modifiers of a registration whose callee is `callee`, which registers through the
    /// test-function member `member` when the inventory recorded one ([`crate::inventory::Site::member`]).
    pub fn modifiers(&mut self, callee: NodeId, member: Option<NodeId>) -> Modifiers {
        self.modifiers_with_row_limit(callee, member, usize::MAX).0
    }

    /// Reads scheduling flags, chain identity and empty tables without materializing nonempty rows.
    pub(crate) fn modifiers_without_row_values(
        &mut self,
        callee: NodeId,
        member: Option<NodeId>,
    ) -> Modifiers {
        self.modifiers_with_row_limit(callee, member, 0).0
    }

    /// Reads chain modifiers and returns the known row count of a table refused by the allowance.
    pub(crate) fn modifiers_with_row_limit(
        &mut self,
        callee: NodeId,
        member: Option<NodeId>,
        max_rows: usize,
    ) -> (Modifiers, Option<usize>) {
        let tree = self.tree;
        let dialect = self.setting.dialect;
        let mut modifiers = Modifiers::default();
        let mut over_limit = None;
        let mut steps = Vec::new();
        // Where the table's `(rows)` and member sit in `steps`, which is built innermost last.
        let mut table_at = None;
        let mut current = tree.inner(callee);
        loop {
            // The member is the API function it names; what it was read from does not apply.
            if member == Some(current) {
                let name = tree
                    .child(current, "property")
                    .and_then(|property| tree.text(property, "name"))
                    .unwrap_or_default();
                let canonical = dialect
                    .registration(name)
                    .map_or(name, |registration| registration.canonical);
                steps.push(format!("api:{canonical}"));
                break;
            }
            match tree.kind(current) {
                "MemberExpression" if !tree.flag(current, "computed") => {
                    let name = tree
                        .child(current, "property")
                        .and_then(|property| tree.text(property, "name"))
                        .unwrap_or_default();
                    match dialect.chain_member(name) {
                        Some(Chain::ExpectedFailure) => modifiers.fails = true,
                        // Recorded, not keyed: `skip`/`todo` change nothing the test checks, but
                        // a report marks a participant that does not run.
                        Some(Chain::Skip | Chain::Todo) => modifiers.inert = true,
                        Some(Chain::Focus) => modifiers.focus = true,
                        meaning if scheduling(meaning) => {}
                        _ => steps.push(name.to_owned()),
                    }
                    let Some(object) = tree.child(current, "object") else {
                        break;
                    };
                    current = tree.inner(object);
                }
                "CallExpression" => {
                    let arguments = tree.list(current, "arguments");
                    let Some(callee) = tree.child(current, "callee") else {
                        break;
                    };
                    let callee = tree.inner(callee);
                    modifiers.conditional_may_skip |= self.condition_may_skip(current, callee);
                    let table = match (tree.kind(callee), arguments.as_slice()) {
                        ("MemberExpression", [Some(table)])
                            if tree.kind(tree.inner(*table)) == "ArrayExpression" =>
                        {
                            let member = tree
                                .child(callee, "property")
                                .and_then(|property| tree.text(property, "name"))
                                .and_then(|name| dialect.chain_member(name));
                            match member {
                                Some(Chain::Table(form)) => self
                                    .table_rows(tree.inner(*table), form, max_rows)
                                    .map(|(rows, spread)| {
                                        (
                                            rows,
                                            form == TableRows::Whole,
                                            (tree.inner(*table), spread),
                                        )
                                    }),
                                _ => None,
                            }
                        }
                        _ => None,
                    };
                    match table {
                        Some((rows, whole_rows, source)) => {
                            modifiers.tagged_fields = false;
                            modifiers.tagged_headers.clear();
                            modifiers.array_rows = Some(source);
                            modifiers.set_table(rows, whole_rows, &mut over_limit);
                            steps.push("(rows)".to_owned());
                            table_at = Some(steps.len());
                        }
                        None => {
                            let arguments: Vec<String> = arguments
                                .into_iter()
                                .flatten()
                                .map(|argument| self.of(argument))
                                .collect();
                            steps.push(format!("({})", arguments.join(",")));
                        }
                    }
                    current = callee;
                }
                "TaggedTemplateExpression" => {
                    if let Some((rows, fields, headers)) = self.tagged_rows(current, max_rows) {
                        modifiers.array_rows = None;
                        modifiers.tagged_fields = fields;
                        modifiers.tagged_headers = headers;
                        modifiers.set_table(rows, true, &mut over_limit);
                        steps.push("(rows)".to_owned());
                        table_at = Some(steps.len());
                        current = tree.inner(
                            tree.child(current, "tag")
                                .expect("a proved tag has a callee"),
                        );
                        continue;
                    }
                    let quasi = tree.child(current, "quasi").map(|quasi| self.of(quasi));
                    steps.push(format!("`{}`", quasi.unwrap_or_default()));
                    let Some(tag) = tree.child(current, "tag") else {
                        break;
                    };
                    current = tree.inner(tag);
                }
                _ => {
                    let root = self.of(current);
                    // A global registration name is the API it names.
                    let api = root
                        .strip_prefix("g:")
                        .and_then(|name| dialect.registration(name))
                        .map(|registration| format!("api:{}", registration.canonical));
                    steps.push(api.unwrap_or(root));
                    break;
                }
            }
        }
        let untabled: Vec<&String> = steps
            .iter()
            .enumerate()
            .filter(|(index, _)| table_at.is_none_or(|at| *index + 1 != at && *index != at))
            .map(|(_, step)| step)
            .rev()
            .collect();
        modifiers.untabled = untabled
            .iter()
            .map(|step| step.as_str())
            .collect::<Vec<_>>()
            .join(".");
        steps.reverse();
        modifiers.chain = steps.join(".");
        (modifiers, over_limit)
    }

    /// The options a registration passes besides its title and callback that change what it
    /// checks, and whether one of them inverts the outcome. Apply any repeat override to the
    /// enclosing count in property order, including writes an opaque key or spread may make.
    pub fn options(
        &mut self,
        arguments: &[NodeId],
        body: NodeId,
        repeat_count: &mut RepeatCount,
    ) -> (Vec<String>, Expected) {
        let tree = self.tree;
        let dialect = self.setting.dialect;
        let mut options = Vec::new();
        let mut fails = false;
        // Uncertainty about the outcome or whether the larger test runs with these options.
        let mut unread = false;
        for &argument in arguments
            .iter()
            .skip(1)
            .filter(|&&argument| argument != body)
        {
            let inner = tree.inner(argument);
            // Reading the repeat count through a wrapper does not prove the other options
            // allow this test to run and pass. Preserve that boundary for subsumption.
            unread |= inner != argument;
            let argument = inner;
            match tree.kind(argument) {
                // A timeout changes nothing a passing test checks.
                "Literal"
                    if matches!(
                        tree.field_of(argument, "value"),
                        crate::lang::Field::Value(Value::Number(_))
                    ) => {}
                "ObjectExpression" => {
                    let inherited = *repeat_count;
                    for property in tree.list(argument, "properties").into_iter().flatten() {
                        let name = (tree.kind(property) == "Property")
                            .then(|| property_name(tree, property))
                            .flatten();
                        if name == Some(dialect.repeat_option) {
                            let value = tree
                                .child(property, "value")
                                .and_then(|v| self.row_scalar(v));
                            *repeat_count = RepeatCount::from_scalar(value, inherited);
                            continue;
                        }
                        if name.is_none()
                            || (name == Some("__proto__") && !tree.flag(property, "computed"))
                        {
                            *repeat_count = RepeatCount::Unknown;
                        }
                        let meaning = name.and_then(|name| dialect.chain_member(name));
                        let written = self.literal_bool(property);
                        unread |= name.is_none()
                            || (meaning == Some(Chain::ExpectedFailure) && written.is_none());
                        let scheduled = scheduling(meaning)
                            || name.is_some_and(|name| dialect.scheduling_options.contains(&name));
                        if meaning == Some(Chain::ExpectedFailure) && written == Some(true) {
                            fails = true;
                        } else if !scheduled {
                            options.push(self.of(property));
                        }
                    }
                }
                _ => {
                    unread = true;
                    // A computed timeout such as 120_000 * 3 cannot supply option properties.
                    let primitive = matches!(
                        tree.kind(argument),
                        "BinaryExpression" | "UnaryExpression" | "TemplateLiteral"
                    ) || self.row_scalar(argument).is_some();
                    if !primitive {
                        *repeat_count = RepeatCount::Unknown;
                    }
                    options.push(self.of(argument));
                }
            }
        }
        let expected = if fails {
            Expected::Failure
        } else if unread {
            Expected::Unknown
        } else {
            Expected::Pass
        };
        (options, expected)
    }

    /// Option `property`'s value when it is a boolean literal.
    fn literal_bool(&self, property: NodeId) -> Option<bool> {
        let tree = self.tree;
        let value = tree.child(property, "value")?;
        match tree.field_of(value, "value") {
            crate::lang::Field::Value(Value::Bool(flag)) if tree.kind(value) == "Literal" => {
                Some(*flag)
            }
            _ => None,
        }
    }

    /// Whether an options object among `arguments` keeps the test from running, the way
    /// [`Modifiers::inert`] records it for a chain (`{ skip: true }`, `{ todo: true }`). Read it
    /// through [`Normalizer::activation`].
    pub(super) fn inert_options(&self, arguments: &[NodeId]) -> bool {
        self.option_writes(arguments, &[Chain::Skip, Chain::Todo], |written| {
            written == Some(true)
        })
    }

    /// Whether an options object among `arguments` may keep the test from running: a `skip` or
    /// `todo` whose last write is anything but literal `false` (`{ skip: flag }`,
    /// `{ ...options }`). Read it through [`Normalizer::activation`].
    pub(super) fn may_skip_options(&self, arguments: &[NodeId]) -> bool {
        self.option_writes(arguments, &[Chain::Skip, Chain::Todo], |written| {
            written != Some(false)
        })
    }

    /// Whether an options object among `arguments` may focus the test: an `only` whose last write
    /// is anything but literal `false`. Read it through [`Normalizer::activation`].
    pub(super) fn may_focus_options(&self, arguments: &[NodeId]) -> bool {
        self.option_writes(arguments, &[Chain::Focus], |written| written != Some(false))
    }

    /// Whether an options object among `arguments` ends with a value of one of the `keys` that
    /// satisfies `counts`. Each key takes its last write in property order: a boolean literal is
    /// `Some`, any other value `None`. A spread or a key with no static name may write any key, so
    /// it leaves every one `None`.
    fn option_writes(
        &self,
        arguments: &[NodeId],
        keys: &[Chain],
        counts: impl Fn(Option<bool>) -> bool,
    ) -> bool {
        let tree = self.tree;
        let dialect = self.setting.dialect;
        arguments
            .iter()
            .skip(1)
            .map(|&argument| tree.inner(argument))
            .filter(|&argument| tree.kind(argument) == "ObjectExpression")
            .any(|object| {
                // The last write to each key; the outer `None` is no write at all.
                let mut written: Vec<Option<Option<bool>>> = vec![None; keys.len()];
                for property in tree.list(object, "properties").into_iter().flatten() {
                    let name = (tree.kind(property) == "Property")
                        .then(|| property_name(tree, property))
                        .flatten();
                    let Some(name) = name else {
                        written.fill(Some(None));
                        continue;
                    };
                    let key = dialect
                        .chain_member(name)
                        .and_then(|meaning| keys.iter().position(|key| *key == meaning));
                    if let Some(key) = key {
                        written[key] = Some(self.literal_bool(property));
                    }
                }
                written.into_iter().flatten().any(&counts)
            })
    }

    /// The rows of a table literal: a spreading table spreads array rows when every row is one,
    /// a whole-row table never does. Outer holes register nothing; spreads remain unreadable.
    fn table_rows(
        &self,
        table: NodeId,
        form: TableRows,
        max_rows: usize,
    ) -> Option<(TableRead, bool)> {
        let tree = self.tree;
        let mut spread = form == TableRows::Spread;
        let mut count = 0;
        for row in tree.list_entries(table, "elements").flatten() {
            if tree.kind(row) == "SpreadElement" {
                return None;
            }
            spread = spread && tree.kind(tree.inner(row)) == "ArrayExpression";
            count += 1;
        }
        let plain_cell =
            |cell: Option<NodeId>| cell.filter(|cell| tree.kind(*cell) != "SpreadElement");
        // Complete the shape proof before allocating even the first row payload.
        if spread {
            for row in tree.list_entries(table, "elements").flatten() {
                if tree
                    .list_entries(tree.inner(row), "elements")
                    .any(|cell| plain_cell(cell).is_none())
                {
                    return None;
                }
            }
        }
        if count > max_rows {
            return Some((TableRead::OverLimit(count), spread));
        }
        #[cfg(test)]
        self.materialized_table_rows
            .set(self.materialized_table_rows.get() + count);
        let rows = tree
            .list_entries(table, "elements")
            .enumerate()
            .filter_map(|(index, row)| row.map(|row| (index, row)))
            .map(|(index, row)| {
                let value = self.literal_table_row(row, spread)?;
                Some(TableRow { index, value })
            })
            .collect::<Option<_>>()?;
        Some((TableRead::Rows(rows), spread))
    }

    /// Construct one row from the same proven literal-array layout as full materialization.
    pub(crate) fn literal_table_row(&self, row: NodeId, spread: bool) -> Option<Row> {
        let tree = self.tree;
        let inner = tree.inner(row);
        match tree.kind(inner) {
            "ArrayExpression" if spread => tree
                .list_entries(inner, "elements")
                .map(|cell| cell.filter(|&cell| tree.kind(cell) != "SpreadElement"))
                .collect::<Option<_>>()
                .map(Row::Spread),
            "ObjectExpression" => {
                let properties = tree
                    .list_entries(inner, "properties")
                    .map(|property| {
                        let property = property?;
                        let plain = tree.kind(property) == "Property"
                            && !tree.flag(property, "computed")
                            && !tree.flag(property, "method")
                            && tree.text(property, "kind") == Some("init");
                        let name = property_name(tree, property)?;
                        // `__proto__:` sets the prototype a missing key is read from.
                        if !plain || name == "__proto__" {
                            return None;
                        }
                        Some((name.to_owned(), tree.child(property, "value")?))
                    })
                    .collect::<Option<_>>();
                Some(Row::Whole(row, properties))
            }
            _ => Some(Row::Whole(row, None)),
        }
    }

    /// Read a string-only or rectangular tagged table, retaining whether it supplies named fields.
    fn tagged_rows(
        &self,
        tagged: NodeId,
        max_rows: usize,
    ) -> Option<(TableRead, bool, Vec<String>)> {
        let tree = self.tree;
        let tag = tree.inner(tree.child(tagged, "tag")?);
        if tree.kind(tag) != "MemberExpression" || tree.flag(tag, "computed") {
            return None;
        }
        let member = tree.text(tree.child(tag, "property")?, "name")?;
        if !matches!(
            self.setting.dialect.chain_member(member),
            Some(Chain::Table(_))
        ) {
            return None;
        }
        let quasi = tree.child(tagged, "quasi")?;
        let mut quasis = tree.list_entries(quasi, "quasis");
        let expressions = tree.list_entries(quasi, "expressions");
        let text = |node| {
            let crate::lang::Field::Object(fields) = tree.field_of(node, "value") else {
                return None;
            };
            fields
                .iter()
                .find_map(|(key, field)| match (&**key, field) {
                    ("cooked", crate::lang::Field::Value(Value::String(text))) => {
                        Some(text.as_str())
                    }
                    _ => None,
                })
        };
        let first = text(quasis.next()??)?;
        if expressions.len() == 0 {
            return (first.len() <= 65_536).then(|| {
                if max_rows == 0 {
                    return (TableRead::OverLimit(1), false, Vec::new());
                }
                #[cfg(test)]
                self.materialized_table_rows
                    .set(self.materialized_table_rows.get() + 1);
                (
                    TableRead::Rows(vec![TableRow {
                        index: 0,
                        value: Row::Whole(quasi, None),
                    }]),
                    false,
                    Vec::new(),
                )
            });
        }
        // Vitest strips ASCII spaces only; other whitespace can be part of the actual key.
        if first
            .rsplit_once('\n')
            .is_none_or(|(_, cells)| !cells.trim().is_empty())
            || first
                .chars()
                .any(|c| c.is_whitespace() && !matches!(c, ' ' | '\n'))
        {
            return None;
        }
        let lines = first
            .lines()
            .filter(|l| !l.trim().is_empty())
            .collect::<Vec<_>>();
        if lines.len() != 1 {
            return None;
        }
        let headers = lines[0].split('|').map(str::trim).collect::<Vec<_>>();
        if headers.is_empty()
            || headers.iter().any(|h| {
                h.is_empty()
                    || !h
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
                    || matches!(*h, "__proto__" | "constructor" | "toString" | "valueOf")
            })
            || headers
                .iter()
                .collect::<std::collections::HashSet<_>>()
                .len()
                != headers.len()
            || !expressions.len().is_multiple_of(headers.len())
            || quasis.len() != expressions.len()
        {
            return None;
        }
        let count = expressions.len() / headers.len();
        let cells = expressions.len();
        // Validate every cell and separator before any row payload is allocated.
        for (index, (cell, separator)) in expressions.zip(quasis).enumerate() {
            cell?;
            let separator = text(separator?)?;
            let last = (index + 1).is_multiple_of(headers.len());
            if (!last && separator.trim() != "|") || (last && !separator.trim().is_empty()) {
                return None;
            }
            if last && index + 1 < cells && !separator.contains('\n') {
                return None;
            }
        }
        if count > max_rows {
            return Some((
                TableRead::OverLimit(count),
                true,
                headers.into_iter().map(str::to_owned).collect(),
            ));
        }
        #[cfg(test)]
        self.materialized_table_rows
            .set(self.materialized_table_rows.get() + count);
        let mut expressions = tree.list_entries(quasi, "expressions").flatten();
        let rows = (0..count)
            .map(|index| TableRow {
                index,
                value: Row::Fields(
                    headers
                        .iter()
                        .map(|header| {
                            (
                                (*header).to_owned(),
                                expressions.next().expect("validated tagged cell"),
                            )
                        })
                        .collect(),
                ),
            })
            .collect();
        Some((
            TableRead::Rows(rows),
            true,
            headers.into_iter().map(str::to_owned).collect(),
        ))
    }

    /// Binds a callback's parameters to one row's cells, with whether every parameter is bound;
    /// `None` when a parameter's shape is not one this reads (a default, a rest element, a nested
    /// pattern) or a cell cannot be written in where it is read.
    pub fn bind_row(
        &mut self,
        parameters: &[NodeId],
        row: &Row,
    ) -> Option<(HashMap<SymbolId, String>, bool)> {
        self.bind_row_mode(parameters, row, false)
    }

    /// The same binding proof as [`Self::bind_row`], with cells rendered by literal kind.
    pub fn bind_row_shape(
        &mut self,
        parameters: &[NodeId],
        row: &Row,
    ) -> Option<(HashMap<SymbolId, String>, bool)> {
        self.bind_row_mode(parameters, row, true)
    }

    /// Binds cells using one proof for both exact and structural forms.
    fn bind_row_mode(
        &mut self,
        parameters: &[NodeId],
        row: &Row,
        structural: bool,
    ) -> Option<(HashMap<SymbolId, String>, bool)> {
        if self.structure.direct_eval {
            return None;
        }
        let tree = self.tree;
        let undefined = || "g:undefined".to_owned();
        let mut bound = HashMap::new();
        match row {
            Row::Fields(properties) => {
                if properties
                    .iter()
                    .any(|(_, cell)| self.row_scalar(*cell).is_none())
                {
                    return None;
                }
                self.tagged_bindings(
                    parameters,
                    |key| properties.iter().any(|(name, _)| name == key),
                    |normalizer, key, symbol| {
                        let value = match properties.iter().find(|(name, _)| name == key) {
                            Some((_, node)) => normalizer.cell(symbol, *node, structural)?,
                            None => undefined(),
                        };
                        bound.insert(symbol, value);
                        Some(())
                    },
                )?;
            }
            Row::Spread(cells) => {
                for (index, &parameter) in parameters.iter().enumerate() {
                    if tree.kind(parameter) != "Identifier" {
                        return None;
                    }
                    let symbol = self.immutable_parameter(parameter)?;
                    let value = match cells.get(index) {
                        Some(&cell) => self.cell(symbol, cell, structural)?,
                        None => undefined(),
                    };
                    bound.insert(symbol, value);
                }
            }
            Row::Whole(value, properties) => match parameters.first().copied() {
                None => {}
                Some(parameter) if tree.kind(parameter) == "Identifier" => {
                    let symbol = self.immutable_parameter(parameter)?;
                    let cell = self.cell(symbol, *value, structural)?;
                    bound.insert(symbol, cell);
                }
                Some(parameter) if tree.kind(parameter) == "ObjectPattern" => {
                    let properties = properties.as_ref()?;
                    for property in tree.list(parameter, "properties") {
                        let property = property?;
                        if tree.kind(property) != "Property" {
                            return None;
                        }
                        let binding = tree.child(property, "value")?;
                        if tree.kind(binding) != "Identifier" {
                            return None;
                        }
                        let key = property_name(tree, property)?.to_owned();
                        let symbol = self.immutable_parameter(binding)?;
                        let value = match properties.iter().rev().find(|(name, _)| *name == key) {
                            Some((_, cell)) => self.cell(symbol, *cell, structural)?,
                            // A key the object lacks is read from `Object.prototype`.
                            None if OBJECT_PROTOTYPE.contains(&key.as_str()) => return None,
                            None => undefined(),
                        };
                        bound.insert(symbol, value);
                    }
                }
                Some(_) => return None,
            },
        }
        let every = matches!(row, Row::Spread(_)) || parameters.len() <= 1;
        Some((bound, every))
    }

    /// Check a tagged callback before its table cells have been materialized.
    pub(crate) fn accepts_tagged_parameters(
        &mut self,
        parameters: &[NodeId],
        headers: &[String],
    ) -> bool {
        self.tagged_bindings(
            parameters,
            |key| headers.iter().any(|name| name == key),
            |_, _, _| Some(()),
        )
        .is_some()
    }

    /// Visit the callback's field bindings using only its owned parameter pattern.
    fn tagged_bindings(
        &mut self,
        parameters: &[NodeId],
        owns: impl Fn(&str) -> bool,
        mut visit: impl FnMut(&mut Self, &str, SymbolId) -> Option<()>,
    ) -> Option<()> {
        let tree = self.tree;
        let Some(&parameter) = parameters.first() else {
            return Some(());
        };
        if tree.kind(parameter) != "ObjectPattern" {
            return None;
        }
        for property in tree.list_entries(parameter, "properties").flatten() {
            if tree.kind(property) != "Property" || tree.flag(property, "computed") {
                return None;
            }
            let binding = tree.child(property, "value")?;
            if tree.kind(binding) != "Identifier" {
                return None;
            }
            let key = property_name(tree, property)?;
            if OBJECT_PROTOTYPE.contains(&key) && !owns(key) {
                return None;
            }
            visit(self, key, self.immutable_parameter(binding)?)?;
        }
        Some(())
    }

    /// The parameter's symbol when it is [`proof::Immutable`], so every read sees the row's value.
    pub(super) fn immutable_parameter(&self, parameter: NodeId) -> Option<SymbolId> {
        let symbol = self.scopes.symbol_at(self.tree.span(parameter).start)?;
        let declarations = self
            .declarations
            .get_or_init(|| proof::Declarations::of(self.tree, self.scopes));
        proof::immutable(self.scopes, symbol, declarations.get(symbol))?;
        Some(symbol)
    }

    /// A cell's normal form to write in for `symbol`: a cell that creates or allocates an object
    /// is evaluated once per row, so written in at every read it would be one object per read.
    ///
    /// A cell that reads a binding something reassigns is not written in either: the row holds the
    /// value it had when the test registered, which the binding may no longer hold when it runs.
    fn cell(&mut self, symbol: SymbolId, cell: NodeId, structural: bool) -> Option<String> {
        if self.row_callback_uses_receiver(symbol) {
            return None;
        }
        if let Some(value) = self.row_scalar(cell) {
            return self.scalar_form(&value, structural);
        }
        let tree = self.tree;
        let reassigned = std::iter::once(cell)
            .chain(tree.descendants(cell))
            .filter(|&node| tree.kind(node) == "Identifier")
            .filter_map(|node| self.scopes.symbol_at(tree.span(node).start))
            .any(|read| proof::unwritten(self.scopes, read).is_none());
        if reassigned {
            return None;
        }
        let reads = self.scopes.symbol(symbol).references.len();
        let fresh = form::creates(self, cell) || form::allocates(self.tree, cell);
        if fresh && reads > 1 && !self.readonly_row_data(symbol, cell) {
            return None;
        }
        if structural
            && matches!(
                tree.kind(tree.inner(cell)),
                "ObjectExpression" | "ArrayExpression"
            )
            && self.literal_row_data(cell, &HashMap::new())
        {
            return self.row_data_shape(cell, &HashMap::new());
        }
        Some(self.render(cell, HashMap::new(), false, structural))
    }
}
