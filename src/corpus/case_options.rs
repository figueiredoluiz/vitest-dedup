//! Inherited and local test options for one proved callback.

use super::{normal, runners, table_frames, NodeId, Normalizer, Structure};
use std::collections::HashMap;

pub(super) struct Input<'a> {
    pub module: runners::Module<'a>,
    pub structure: &'a Structure,
    pub members: &'a HashMap<NodeId, NodeId>,
    pub contexts: &'a HashMap<Option<NodeId>, String>,
    pub suite_frame: &'a table_frames::Frame,
    pub suites: &'a [NodeId],
    pub arguments: &'a [NodeId],
    pub body: NodeId,
    pub modifiers: &'a normal::Modifiers,
}

pub(super) struct Proof {
    pub context: String,
    pub options: String,
    pub fails: &'static str,
    pub expects_failure: bool,
}

struct Inherited {
    context: String,
    repeat_count: normal::RepeatCount,
    expects_failure: bool,
    outcome_unknown: bool,
}

/// Merge inherited and local options, refusing an unknown effective repeat count.
pub(super) fn read(input: Input<'_>, normalizer: &mut Normalizer<'_>) -> Option<Proof> {
    let Inherited {
        mut context,
        mut repeat_count,
        expects_failure: suite_expects_failure,
        outcome_unknown: suite_outcome_unknown,
    } = inherited(&input, normalizer);
    let Input {
        arguments,
        body,
        modifiers,
        ..
    } = input;
    let (options, expected) = normalizer.options(arguments, body, &mut repeat_count);
    match repeat_count {
        normal::RepeatCount::ProjectDefault => {}
        normal::RepeatCount::Fixed(count) => context.push_str(&format!("|repeat-count:{count}")),
        normal::RepeatCount::Unknown => {
            return None;
        }
    }
    let fails = if modifiers.fails || expected == normal::Expected::Failure {
        ".!fails"
    } else {
        ""
    };
    // A larger passing test proves a smaller one's events only when both expect to pass,
    // which options that cannot be read (`{ fails: flag }`, `{ ...o }`) do not establish.
    let expects_failure = suite_expects_failure
        || !fails.is_empty()
        || suite_outcome_unknown
        || expected == normal::Expected::Unknown;
    let options = options.join(",");
    Some(Proof {
        context,
        options,
        fails,
        expects_failure,
    })
}

/// Compose root and suite context in order while tracking inherited outcome and repeat facts.
fn inherited(input: &Input<'_>, normalizer: &mut Normalizer<'_>) -> Inherited {
    let Input {
        module,
        contexts,
        suite_frame,
        suites,
        ..
    } = input;
    let path = module.path;
    let mut context = contexts.get(&None).cloned().unwrap_or_default();
    if suite_frame.isolated {
        context.push_str(&format!(
            "|suite-input:{}:{:?}",
            path.display(),
            suite_frame.rows
        ));
    }
    let mut inherited = Inherited {
        context,
        repeat_count: normal::RepeatCount::ProjectDefault,
        expects_failure: false,
        outcome_unknown: false,
    };
    for &scope in *suites {
        append_suite_options(input, normalizer, scope, &mut inherited);
        if let Some(statements) = contexts.get(&Some(scope)) {
            inherited.context.push('|');
            inherited.context.push_str(statements);
        }
    }
    inherited
}

/// Read options from a known suite call and propagate its effects to inner registrations.
fn append_suite_options(
    input: &Input<'_>,
    normalizer: &mut Normalizer<'_>,
    scope: NodeId,
    inherited: &mut Inherited,
) {
    let tree = &input.module.parsed.tree;
    let structure = input.structure;
    let Some(&call) = structure.suites.get(&scope) else {
        return;
    };
    let Some(suite_callee) = tree.child(call, "callee") else {
        return;
    };
    let suite =
        normalizer.modifiers_without_row_values(suite_callee, input.members.get(&call).copied());
    let suite_arguments: Vec<NodeId> = tree.list(call, "arguments").into_iter().flatten().collect();
    let suite_body = suite_arguments
        .iter()
        .copied()
        .find(|&argument| tree.inner(argument) == scope)
        .unwrap_or(scope);
    let (suite_options, suite_expected) =
        normalizer.options(&suite_arguments, suite_body, &mut inherited.repeat_count);
    let fails = suite.fails || suite_expected == normal::Expected::Failure;
    inherited.expects_failure |= fails;
    inherited.outcome_unknown |= suite_expected == normal::Expected::Unknown;
    if suite.chain.contains('.') || fails || !suite_options.is_empty() {
        inherited.context.push('|');
        inherited.context.push_str(&suite.chain);
        if fails {
            inherited.context.push_str(".!fails");
        }
        inherited.context.push_str(&suite_options.join(","));
    }
}
