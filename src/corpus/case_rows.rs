//! Render a proved test callback under each materialized row.

mod reporting;

use super::{
    case_names, case_options, digest, inventory, normal, Dialect, Exclusion, NodeId, Normalizer,
    Structure, TestCase,
};
use crate::behavior::BindingWork;
use crate::lang::{Parsed, SymbolId};
use std::collections::HashMap;

pub(super) struct Reader<'a, 'model> {
    pub parsed: &'model Parsed,
    pub body: NodeId,
    pub function: Option<NodeId>,
    pub structure: &'a Structure,
    pub suite_provenance: &'a HashMap<NodeId, inventory::Provenance>,
    pub suites: &'a [NodeId],
    pub modifiers: &'a normal::Modifiers,
    pub parameters: Option<&'a [NodeId]>,
    pub names: &'a case_names::Names<'a>,
    pub record: &'a TestCase,
    pub dialect: &'a Dialect,
    pub context: case_options::Proof,
    pub module_context: &'a str,
    pub may_skip: bool,
    pub module_normalizer: Option<&'a Normalizer<'model>>,
}

pub(super) struct TraceWork<'a> {
    pub retain_tests: bool,
    pub diagnostics: bool,
    pub ordinary: &'a mut BindingWork,
    pub diagnostic: &'a mut BindingWork,
}

impl TraceWork<'_> {
    pub(super) fn reborrow(&mut self) -> TraceWork<'_> {
        TraceWork {
            retain_tests: self.retain_tests,
            diagnostics: self.diagnostics,
            ordinary: self.ordinary,
            diagnostic: self.diagnostic,
        }
    }
}

#[derive(Default)]
struct BoundRow {
    bindings: HashMap<SymbolId, String>,
    every: bool,
    unbound: String,
}

struct Output<'a> {
    ordinal: usize,
    row: &'a BoundRow,
    body_keys: [u64; 3],
    row_prefix_known: bool,
    parameterization_uncertain: bool,
}

impl<'model> Reader<'_, 'model> {
    pub(super) fn render(
        &self,
        normalizer: &mut Normalizer<'model>,
        mut work: TraceWork<'_>,
        tests: &mut Vec<TestCase>,
    ) -> Result<(), Exclusion> {
        let rows = bind_rows(normalizer, self.modifiers, self.parameters);
        let row_prefix_known = self.row_prefix_known();
        // Reachability depends on the module's tree and scopes, independent of suite-row values.
        let parameterization_uncertain = self
            .module_normalizer
            .unwrap_or(normalizer)
            .parameterization_uncertain(self.body);
        let keys = self
            .body_keys(normalizer, &rows)
            .ok_or(Exclusion::TruncatedBody)?;
        for (ordinal, (row, body_keys)) in rows.iter().zip(keys).enumerate() {
            tests.push(reporting::render_case(
                self,
                normalizer,
                Output {
                    ordinal,
                    row,
                    body_keys,
                    row_prefix_known,
                    parameterization_uncertain,
                },
                &mut work,
            ));
        }
        Ok(())
    }

    fn row_prefix_known(&self) -> bool {
        self.suites.iter().all(|scope| {
            self.structure.suites.get(scope).is_some_and(|&call| {
                self.suite_provenance.get(&call).is_some_and(|&provenance| {
                    normal::row_identity::suite_prefix_known(self.parsed, call, provenance)
                })
            })
        })
    }

    fn chain(&self, bound: bool) -> &str {
        if self.modifiers.rows.is_some() && bound {
            &self.modifiers.untabled
        } else {
            &self.modifiers.chain
        }
    }

    fn body_keys(
        &self,
        normalizer: &mut Normalizer<'model>,
        rows: &[BoundRow],
    ) -> Option<Vec<[u64; 3]>> {
        let case_options::Proof {
            fails,
            options,
            context,
            ..
        } = &self.context;
        rows.iter()
            .map(|row| {
                let BoundRow {
                    bindings: bound,
                    every,
                    unbound,
                } = row;
                normalizer.take_truncated();
                let rendered = normalizer.substituted(self.body, bound.clone(), *every);
                if normalizer.take_truncated() {
                    return None;
                }
                let chain = self.chain(*every);
                let key = format!(
                    "{chain}{fails}\u{1}{options}\u{1}{unbound}\u{1}{rendered}\u{1}{context}"
                );
                Some([
                    digest(&key),
                    digest(&format!("{key}\u{1}{}", self.module_context)),
                    digest(&rendered),
                ])
            })
            .collect()
    }
}

fn bind_rows(
    normalizer: &mut Normalizer<'_>,
    modifiers: &normal::Modifiers,
    parameters: Option<&[NodeId]>,
) -> Vec<BoundRow> {
    match &modifiers.rows {
        None => vec![BoundRow::default()],
        Some(rows) => rows
            .iter()
            .map(|row| {
                match parameters.and_then(|parameters| normalizer.bind_row(parameters, &row.value))
                {
                    Some((bindings, every)) => BoundRow {
                        bindings,
                        every,
                        unbound: String::new(),
                    },
                    None => {
                        let cells: Vec<NodeId> = match &row.value {
                            normal::Row::Spread(cells) => cells.clone(),
                            normal::Row::Whole(row, _) => vec![*row],
                            normal::Row::Fields(fields) => {
                                fields.iter().map(|(_, node)| *node).collect()
                            }
                        };
                        let written: Vec<String> = match &row.value {
                            normal::Row::Fields(fields) => fields
                                .iter()
                                .map(|(name, node)| format!("{name:?}:{}", normalizer.of(*node)))
                                .collect(),
                            _ => cells.into_iter().map(|cell| normalizer.of(cell)).collect(),
                        };
                        BoundRow {
                            bindings: HashMap::new(),
                            every: false,
                            unbound: written.join(","),
                        }
                    }
                }
            })
            .collect(),
    }
}
