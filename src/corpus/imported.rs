//! Attach proved helper executions to the file that invokes them.

use super::{digest, records, runners, Hooks, TestCase};
use crate::lang::NodeId;
use crate::normal::{Normalizer, Structure};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

pub(super) struct Caller<'a> {
    pub structure: &'a Structure,
    pub names: &'a HashMap<NodeId, Option<String>>,
    pub displays: &'a HashMap<NodeId, Option<String>>,
    pub caller_context: Option<&'a str>,
}

impl Caller<'_> {
    /// Resolve the entire prefix through the requested title view or leave it unknown.
    fn prefix(
        &self,
        scopes: &[NodeId],
        titles: &HashMap<NodeId, Option<String>>,
    ) -> Option<Vec<String>> {
        scopes
            .iter()
            .map(|scope| {
                self.structure
                    .suites
                    .get(scope)
                    .and_then(|call| titles.get(call))?
                    .clone()
            })
            .collect()
    }
}

pub(super) struct Contributions {
    pub helper_sources: BTreeMap<PathBuf, String>,
    pub hooks: Vec<runners::ImportedHook>,
    pub diagnostic_hooks: Vec<(PathBuf, records::DiagnosticHook)>,
    pub test_sites: Vec<NodeId>,
    pub admitted_calls: Vec<NodeId>,
    pub scheduling_safe: bool,
}

/// Retain admitted expansion records and the caller-side sites needed for hook scheduling.
pub(super) fn collect(
    calls: Vec<runners::Expansion>,
    titles: &Caller<'_>,
    normalizer: &Normalizer<'_>,
    tests: &mut Vec<TestCase>,
) -> Contributions {
    let mut helper_sources = BTreeMap::new();
    let mut imported_hooks = Vec::new();
    let scheduling_safe = calls.iter().all(|call| call.scheduling_safe);
    let mut imported_diagnostic_hooks = Vec::new();
    let imported_tests: Vec<_> = calls
        .iter()
        .filter(|expansion| expansion.tests.iter().any(TestCase::witnesses_hooks))
        .map(|expansion| expansion.call)
        .collect();
    let admitted_calls: Vec<_> = calls.iter().map(|expansion| expansion.call).collect();
    for expansion in calls {
        let mut expansion_tests = expansion.tests;
        prefix_titles(titles, normalizer, expansion.call, &mut expansion_tests);
        tests.extend(expansion_tests);
        helper_sources.extend(expansion.sources);
        imported_hooks.extend(expansion.hooks);
        imported_diagnostic_hooks.extend(expansion.diagnostic_hooks);
    }
    let imported_context = lifecycle_context(&imported_hooks);
    if !imported_context.is_empty() {
        contextualize_imported_tests(tests, &imported_context);
    }
    if let Some(context) = titles.caller_context {
        contextualize_imported_tests(tests, &format!("caller:{context}"));
    }
    Contributions {
        helper_sources,
        hooks: imported_hooks,
        diagnostic_hooks: imported_diagnostic_hooks,
        test_sites: imported_tests,
        admitted_calls,
        scheduling_safe,
    }
}

/// Apply the caller's suite ancestry separately to comparison names and display titles.
fn prefix_titles(
    titles: &Caller<'_>,
    normalizer: &Normalizer<'_>,
    call: NodeId,
    tests: &mut [TestCase],
) {
    let scopes = normalizer.suites_around(call).unwrap_or_default();
    if scopes.is_empty() {
        return;
    }
    let names = titles.prefix(&scopes, titles.names);
    let displays = titles.prefix(&scopes, titles.displays);
    // The comparison name and the display title are proved apart: a `const` title renders
    // as a name with no literal display. A name with an unproved prefix has none.
    for test in tests {
        test.name = match (&names, test.name.take()) {
            (Some(names), Some(mut segments)) => {
                let mut prefixed = names.clone();
                prefixed.append(&mut segments);
                Some(prefixed)
            }
            _ => None,
        };
        if let (Some(displays), Some(title)) = (&displays, &test.full_title) {
            let mut segments = displays.clone();
            segments.push(title.clone());
            test.full_title = Some(segments.join(" > "));
        }
    }
}

/// Attach effect keys for imported hook declarations that appear in scheduled chains.
pub(super) fn apply_diagnostic_effects(
    imported: &mut [(PathBuf, records::DiagnosticHook)],
    hooks: &Hooks,
) {
    for (path, diagnostic) in imported {
        diagnostic.effect_key = hooks
            .declarations
            .iter()
            .enumerate()
            .find_map(|(index, hook)| {
                (hook.path.as_ref() == Some(path)
                    && hook.span == diagnostic.span
                    && hooks.chains.iter().any(|chain| chain.contains(&index)))
                .then(|| hook.key.as_deref().map(digest))
                .flatten()
            });
    }
}

/// Context surrounding imported registrations belongs to their executions, even though their
/// declarations were normalized in another module.
fn lifecycle_context(imported: &[runners::ImportedHook]) -> String {
    let context: Vec<_> = imported
        .iter()
        .map(|imported| {
            format!(
                "{:?}\u{1}{}",
                imported.hook.timing,
                imported.hook.key.as_deref().unwrap_or("unknown")
            )
        })
        .collect();
    context.join("\u{1}")
}

/// Prevent tests under an imported lifecycle from borrowing equivalence across another caller.
fn contextualize_imported_tests(tests: &mut [TestCase], context: &str) {
    let contextualize = |key: u64| digest(&format!("{key}\u{1}{context}"));
    for test in tests {
        test.key = contextualize(test.key);
        test.module_key = contextualize(test.module_key);
        test.parameterization_key = test.parameterization_key.map(contextualize);
        test.similarity_key = contextualize(test.similarity_key);
        test.subsumption_key = test.subsumption_key.map(contextualize);
        if let Some(views) = &mut test.views {
            views.context = contextualize(views.context);
        }
    }
}
