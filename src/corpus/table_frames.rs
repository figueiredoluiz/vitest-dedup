//! Bounded enclosing suite-row invocations, independent of a child's own table rows.
use crate::lang::{NodeId, Parsed, Scalar, SymbolId};
use crate::normal::{Normalizer, Setting, Structure};
use std::collections::HashMap;
use std::path::Path;

/// Combined allowance for enclosing suite frames and suite-row comparisons in one root file.
pub(super) const MAX_FILE_SUITE_FRAMES: usize = 65_536;

/// Work already performed on the current root file, including its runner invocations.
#[derive(Debug)]
pub(super) struct TableWork {
    /// Closure preflights attempted after inspecting recorded child eligibility.
    #[cfg(test)]
    pub comparison_preflights: usize,
    /// Ambient context normalizations performed for concrete suite frames.
    #[cfg(test)]
    pub frame_contexts_normalized: usize,
    /// Row payloads constructed by suite comparisons, independently of debited comparisons.
    #[cfg(test)]
    pub comparison_rows_materialized: usize,
    /// Transient rows examined by bounded comparison eligibility lookahead.
    #[cfg(test)]
    pub comparison_rows_probed: usize,
    pub cases_used: usize,
    pub suite_rows_used: usize,
    /// Source-local completion proofs share this finite allowance across the root file.
    pub operand_work_left: usize,
    /// Maximum number of enclosing frames for one declaration.
    pub frames_per_declaration: usize,
}

impl Default for TableWork {
    /// Start a new file with its full row and frame allowances.
    fn default() -> Self {
        Self {
            #[cfg(test)]
            comparison_preflights: 0,
            #[cfg(test)]
            frame_contexts_normalized: 0,
            #[cfg(test)]
            comparison_rows_materialized: 0,
            #[cfg(test)]
            comparison_rows_probed: 0,
            cases_used: 0,
            suite_rows_used: 0,
            operand_work_left: 65_536,
            frames_per_declaration: 2048,
        }
    }
}

impl TableWork {
    /// Suite rows still available to enclosing frames or suite comparisons.
    pub fn suite_remaining(&self) -> usize {
        MAX_FILE_SUITE_FRAMES - self.suite_rows_used
    }
}

/// A suite row's own values and rendered ancestry; identifiers belong to this parsed module.
#[derive(Clone, Debug)]
pub(super) struct Frame {
    /// Whether an enclosing table has been expanded.
    pub table: bool,
    /// Whether every input and activation was proven.
    pub proven: bool,
    /// Building this site's enclosing frames would exceed the shared file allowance.
    pub over_limit: bool,
    /// A readonly literal array is opaque and can compare only within this invocation.
    pub isolated: bool,
    /// Primitive bindings shared by this invocation's children.
    pub values: HashMap<SymbolId, Scalar>,
    /// Comparison titles, by suite registering call.
    pub names: HashMap<NodeId, Option<String>>,
    /// Display titles, separately from comparison proof.
    pub display: HashMap<NodeId, Option<String>>,
    /// Ancestor table declarations and their invocation ordinals.
    pub rows: Vec<(u32, usize)>,
    /// The file's formatting, when an enclosing row title is not supported on it yet.
    pub unsupported: Option<crate::framework::Formatting>,
}

impl Default for Frame {
    /// A non-table scope contributes no new invocation identity.
    fn default() -> Self {
        Self {
            table: false,
            proven: true,
            over_limit: false,
            isolated: false,
            values: HashMap::new(),
            names: HashMap::new(),
            display: HashMap::new(),
            rows: Vec::new(),
            unsupported: None,
        }
    }
}

/// The declaration and comparison work that its parent frames must leave available.
pub(super) struct Request {
    pub node: NodeId,
    pub comparison_rows: usize,
}

/// Expands the cartesian parent rows in lexical order, retaining uncertainty as a refusal.
pub(super) fn around(
    path: &Path,
    parsed: &Parsed,
    structure: &Structure,
    setting: Setting,
    request: Request,
    found: &crate::inventory::Inventory,
    work: &mut TableWork,
) -> Vec<Frame> {
    let mut normalizer = Normalizer::new(path, parsed, setting, structure);
    let Some(scopes) = normalizer.suites_around(request.node) else {
        return vec![Frame::default()];
    };
    let tree = &parsed.tree;
    let table = |callee| {
        std::iter::once(callee)
            .chain(tree.descendants(callee))
            .any(|n| {
                tree.kind(n) == "MemberExpression"
                    && tree
                        .child(n, "property")
                        .and_then(|p| tree.text(p, "name"))
                        .is_some_and(|name| {
                            matches!(
                                setting.dialect.chain_member(name),
                                Some(crate::framework::Chain::Table(_))
                            )
                        })
            })
    };
    if !scopes.iter().any(|scope| {
        structure
            .suites
            .get(scope)
            .and_then(|call| tree.child(*call, "callee"))
            .is_some_and(table)
    }) {
        return vec![Frame::default()];
    }
    // Count-only facts can reject the complete plan before any discarded row is charged.
    // Values depending on parent rows stay on the existing incremental path below.
    let (mut parents, mut cost, mut complete) = (1usize, 0usize, true);
    for scope in &scopes {
        let Some(callee) = structure
            .suites
            .get(scope)
            .and_then(|&call| tree.child(call, "callee"))
        else {
            complete = false;
            continue;
        };
        let (modifiers, count) = normalizer.modifiers_with_row_limit(callee, None, 0);
        let rows = match count.or_else(|| modifiers.rows.map(|rows| rows.len())) {
            Some(rows) => rows,
            None if !table(callee) => continue,
            None => {
                complete = false;
                continue;
            }
        };
        let frames = parents.saturating_mul(rows);
        parents = frames;
        cost = cost.saturating_add(frames);
    }
    if complete {
        cost = cost.saturating_add(parents.saturating_mul(request.comparison_rows));
    }
    if parents > work.frames_per_declaration || cost > work.suite_remaining() {
        return vec![Frame {
            table: true,
            proven: false,
            over_limit: cost > work.suite_remaining(),
            ..Frame::default()
        }];
    }
    let mut frames = vec![Frame::default()];
    for scope in scopes {
        let Some(&call) = structure.suites.get(&scope) else {
            continue;
        };
        let Some(callee) = tree.child(call, "callee") else {
            continue;
        };
        let mut next = Vec::new();
        for (parent_ordinal, frame) in frames.into_iter().enumerate() {
            let mut normalizer = Normalizer::new(path, parsed, setting, structure)
                .for_suite_values(frame.values.clone());
            let declaration_remaining = work.frames_per_declaration.saturating_sub(next.len());
            let remaining = work
                .suite_remaining()
                .saturating_sub(request.comparison_rows);
            let (modifiers, refused) = normalizer.modifiers_with_row_limit(
                callee,
                None,
                remaining.min(declaration_remaining),
            );
            if let Some(rows) = refused {
                return vec![Frame {
                    table: true,
                    proven: false,
                    over_limit: rows > remaining,
                    ..Frame::default()
                }];
            }
            let registration_body =
                found
                    .sites
                    .iter()
                    .find(|s| s.node == call)
                    .is_some_and(|site| {
                        site.labels
                            .iter()
                            .all(|label| matches!(label, crate::inventory::Label::RegistrationBody))
                    });
            let Some(rows) = modifiers.rows else {
                // Ordinary suites need no extra invocation. Unknown table calls keep one
                // refused population marker rather than pretending their rows are proven.
                let is_table = table(callee);
                let mut frame = frame;
                frame.proven &= registration_body;
                let arguments = tree
                    .list(call, "arguments")
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>();
                frame.proven &= normalizer.active_suite(callee, &arguments);
                if is_table {
                    frame.table = true;
                    frame.proven = false;
                }
                next.push(frame);
                continue;
            };
            work.suite_rows_used += rows.len();
            let arguments = tree
                .list(call, "arguments")
                .into_iter()
                .flatten()
                .collect::<Vec<_>>();
            let active = normalizer.active_suite(callee, &arguments);
            let callback = normalizer.callback(call).and_then(|c| c.function);
            let pattern = crate::normal::titles::title(parsed, call);
            let stride = rows
                .iter()
                .map(|row| row.index)
                .max()
                .and_then(|n| n.checked_add(1))
                .unwrap_or(1);
            for row in rows {
                let mut child = frame.clone();
                child.table = true;
                let Some(invocation) = parent_ordinal
                    .checked_mul(stride)
                    .and_then(|base| base.checked_add(row.index))
                else {
                    return vec![Frame {
                        table: true,
                        proven: false,
                        ..Frame::default()
                    }];
                };
                child.rows.push((tree.span(call).start, invocation));
                child.proven &= registration_body;
                let values = callback.and_then(|f| normalizer.suite_row_values(f, &row.value));
                child.proven &= active && values.is_some();
                if let Some((values, isolated)) = values {
                    child.values.extend(values);
                    child.isolated |= isolated;
                }
                normalizer.take_unsupported_title();
                child.names.insert(
                    call,
                    pattern.as_deref().and_then(|p| {
                        normalizer.render_table_title(
                            parsed,
                            p,
                            &row,
                            modifiers.whole_rows,
                            crate::framework::TitleMode::Comparison,
                        )
                    }),
                );
                child.display.insert(
                    call,
                    pattern.as_deref().and_then(|p| {
                        normalizer.render_table_title(
                            parsed,
                            p,
                            &row,
                            modifiers.whole_rows,
                            crate::framework::TitleMode::Display,
                        )
                    }),
                );
                child.unsupported = child.unsupported.or(normalizer.take_unsupported_title());
                next.push(child);
            }
        }
        frames = next;
    }
    frames
}
