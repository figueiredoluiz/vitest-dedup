//! Case refusal precedence after the registration and its frame have been proved.

use super::{inventory, lang, normal, table_frames, Exclusion, NodeId, Normalizer};
use crate::lang::Parsed;
use std::collections::HashSet;

/// Whether a benchmark's option argument is plain data: a literal, or an object literal whose
/// every property is a written key with a literal value. Anything else may hold a `setup` or
/// `teardown` that runs around the benchmark, whose effects are not read.
fn plain_options(tree: &lang::Tree, node: NodeId) -> bool {
    let literal = |value: Option<NodeId>| {
        value.is_some_and(|value| tree.kind(tree.inner(value)) == "Literal")
    };
    let entries = tree.list(node, "properties");
    literal(Some(node))
        || (tree.kind(node) == "ObjectExpression"
            && entries.iter().all(Option::is_some)
            && entries.into_iter().flatten().all(|entry| {
                let written = tree.kind(entry) == "Property" && !tree.flag(entry, "computed");
                written && literal(tree.child(entry, "value"))
            }))
}

pub(super) struct Assessment<'a> {
    pub population: normal::Population,
    pub suite_frame: &'a table_frames::Frame,
    pub enclosing_rows: Option<usize>,
    pub omitted_frames: Option<usize>,
    pub site_capped: bool,
    pub runtime_row: Option<usize>,
    pub frames_per_declaration: usize,
    pub found: &'a inventory::Inventory,
    pub manifest_refused: bool,
    pub refused_scopes: &'a HashSet<Option<NodeId>>,
}

impl Assessment<'_> {
    /// Report the first refusal from population, suite, file, and runner proofs, in that order.
    pub(super) fn refusal(&self, normalizer: &Normalizer<'_>, site: NodeId) -> Option<Exclusion> {
        if self.population == normal::Population::Unknown {
            return Some(Exclusion::UnprovedLoopPopulation);
        }
        if self.unproved_suite() {
            return Some(Exclusion::UnprovedSuiteRow);
        }
        if let Some(refusal) = self.file_refusal() {
            return Some(refusal);
        }
        let refused = self.refused_scopes.contains(&None)
            || normalizer.suites_around(site).is_some_and(|scopes| {
                scopes
                    .iter()
                    .any(|scope| self.refused_scopes.contains(&Some(*scope)))
            });
        refused.then_some(Exclusion::UnprovedRunner)
    }

    /// Check that a table suite has either an identified row or an accounted cap.
    fn unproved_suite(&self) -> bool {
        let frame = self.suite_frame;
        (frame.over_limit && self.enclosing_rows.is_none())
            || self
                .omitted_frames
                .is_some_and(|frames| frames > self.frames_per_declaration)
            || frame.table
                && !frame.over_limit
                && (!frame.proven || (!self.site_capped && self.runtime_row.is_none()))
    }

    /// Use the highest-priority prerequisite refusal recorded for the file.
    fn file_refusal(&self) -> Option<Exclusion> {
        let found = self.found;
        [
            (found.import_limit.is_some(), Exclusion::ImportLimit),
            (self.manifest_refused, Exclusion::UnreadableManifest),
            (found.direct_eval, Exclusion::DynamicBindings),
            (found.non_hoisted_mock, Exclusion::NonHoistedMock),
            (
                found.unreadable_mock_factory,
                Exclusion::UnreadableMockFactory,
            ),
            (found.unreadable_fixture, Exclusion::UnreadableFixture),
        ]
        .into_iter()
        .find_map(|(refused, reason)| refused.then_some(reason))
    }
}

pub(super) struct CallbackInput<'a, 'model> {
    pub parsed: &'model Parsed,
    pub site: NodeId,
    pub arguments: &'a [NodeId],
    pub modifiers: Option<&'a normal::Modifiers>,
    pub title_known: bool,
    pub site_capped: bool,
    pub benchmark: bool,
}

pub(super) struct Ready<'a> {
    pub modifiers: &'a normal::Modifiers,
    pub body: NodeId,
    pub function: Option<NodeId>,
    pub suites: Vec<NodeId>,
}

impl<'a> CallbackInput<'a, '_> {
    /// Check that the callback and its registration context can be normalized together.
    pub(super) fn admit(&self, normalizer: &mut Normalizer<'_>) -> Result<Ready<'a>, Exclusion> {
        let (Some(modifiers), Some(callback)) = (self.modifiers, normalizer.callback(self.site))
        else {
            return Err(self.missing_callback());
        };
        if !self.title_known && !self.site_capped {
            return Err(Exclusion::UnresolvedTitle);
        }
        if !callback.inline {
            return Err(Exclusion::NamedCallback);
        }
        let (body, function) = (callback.argument, callback.function);
        self.check_arguments(normalizer, modifiers, callback)?;
        if callback
            .function
            .is_some_and(|function| self.empty_body(function))
        {
            return Err(Exclusion::EmptyBody);
        }
        let Some(suites) = normalizer.suites_around(self.site) else {
            return Err(Exclusion::RegisteredInsideFunction);
        };
        if function.is_some_and(|function| normalizer.order_dependent(function, !self.benchmark)) {
            return Err(Exclusion::OrderDependentState);
        }
        Ok(Ready {
            modifiers,
            body,
            function,
            suites,
        })
    }

    /// Preserve uncertainty when a spread or unreadable registration can hide a callback.
    fn missing_callback(&self) -> Exclusion {
        // A spread may expand to the callback Vitest runs; only a test with none is a todo.
        let hidden = self.modifiers.is_none()
            || self
                .arguments
                .iter()
                .any(|argument| self.parsed.tree.kind(*argument) == "SpreadElement");
        if hidden {
            Exclusion::UnreadableCallback
        } else {
            Exclusion::NoCallback
        }
    }

    /// Recognize a callback with an empty block body.
    fn empty_body(&self, function: NodeId) -> bool {
        let tree = &self.parsed.tree;
        tree.child(function, "body").is_some_and(|body| {
            tree.kind(body) == "BlockStatement" && tree.list(body, "body").is_empty()
        })
    }

    /// Refuse opaque benchmark options and recheck tagged parameters before accepting a cap.
    fn check_arguments(
        &self,
        normalizer: &mut Normalizer<'_>,
        modifiers: &normal::Modifiers,
        callback: normal::Callback,
    ) -> Result<(), Exclusion> {
        let tree = &self.parsed.tree;
        if self.benchmark
            && self.arguments.iter().skip(1).any(|&argument| {
                let inner = tree.inner(argument);
                inner != tree.inner(callback.argument) && !plain_options(tree, inner)
            })
        {
            return Err(Exclusion::Benchmark);
        }
        if self.site_capped
            && modifiers.tagged_fields
            && parameters(self.parsed, callback.function, modifiers)
                .as_deref()
                .is_none_or(|params| {
                    !normalizer.accepts_tagged_parameters(params, &modifiers.tagged_headers)
                })
        {
            return Err(Exclusion::UnprovedTableRow);
        }
        Ok(())
    }
}

/// Read receiver and parameter facts only for a capped tagged proof or rows about to bind.
pub(super) fn parameters(
    parsed: &Parsed,
    function: Option<NodeId>,
    modifiers: &normal::Modifiers,
) -> Option<Vec<NodeId>> {
    let tree = &parsed.tree;
    let parameters = function
        .map(|function| {
            tree.list(function, "params")
                .into_iter()
                .flatten()
                .collect()
        })
        .unwrap_or_default();
    let observes_input = function.is_some_and(|function| {
        let binds_receiver = tree.kind(function) != "ArrowFunctionExpression";
        let guard_inputs = modifiers.tagged_fields || (binds_receiver && modifiers.rows.is_some());
        guard_inputs
            && tree
                .child(function, "body")
                .is_some_and(|body| crate::lang::uses_receiver(tree, &parsed.scopes, body))
    });
    (!observes_input).then_some(parameters)
}
