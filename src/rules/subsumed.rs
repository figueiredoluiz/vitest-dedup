//! Directional, strict ordered event inclusion: an opt-in review suggestion.

use super::{keyed_trace, over, Files};
use crate::config::Config;
use crate::model::{Finding, GateCase, Rule, Severity};
use crate::pairs::PairBudget;
use std::collections::{BTreeMap, BTreeSet};

/// Compares every eligible same-context row pair, charging candidate work rather than findings.
/// Rows of one declaration never subsume each other; repeated directional declaration claims
/// share a finding, without discarding other rows before comparing their traces.
pub(super) fn run(
    files: &Files,
    config: &Config,
    budget: &mut PairBudget,
    trace_work: &mut PairBudget,
    findings: &mut Vec<Finding>,
) -> bool {
    let severity = config.severity(Rule::SubsumedTest);
    if severity == Severity::Off {
        return true;
    }
    let (entries, groups) = keyed_trace(files, |entry| {
        let case = entry.case;
        (case.exclusion.is_none() && case.trace_complete && case.ordinary_events != 0)
            .then_some((entry.path, case.subsumption_key?))
    });
    // Each declaration pair is one finding; later row pairs of the same two tables add their cases,
    // each once, as they arrive (two long tables would otherwise hold every pair's copy).
    let mut claimed = BTreeMap::new();
    let settle = |findings: &mut Vec<Finding>,
                  claimed: BTreeMap<_, (usize, Option<BTreeSet<GateCase>>)>| {
        for (index, cases) in claimed.into_values() {
            let retained = &mut findings[index].cases;
            if let Some(cases) = cases {
                *retained = cases.into_iter().collect();
            } else {
                retained.sort_unstable();
                retained.dedup();
            }
        }
    };
    for group in groups {
        for left in 0..group.len() {
            for right in left + 1..group.len() {
                if !budget.charge(1) {
                    settle(findings, claimed);
                    return false;
                }
                let a = entries[group[left]];
                let b = entries[group[right]];
                if a.declaration() == b.declaration() || a.case.body == b.case.body {
                    continue;
                }
                let members = if a.case.ordinary_events < b.case.ordinary_events {
                    [a, b]
                } else if b.case.ordinary_events < a.case.ordinary_events {
                    [b, a]
                } else {
                    continue;
                };
                // A larger test that does not run, or may not (`.skip`, `{ todo: flag }`, an
                // enclosing skipped suite), covers nothing proved.
                if members[1].case.may_skip {
                    continue;
                }
                let [small, large] = members.map(|entry| entry.case.trace.as_slice());
                if small.is_empty() || small.len() >= large.len() {
                    continue;
                }
                if !trace_work.charge(large.len() as u64) {
                    settle(findings, claimed);
                    return false;
                }
                if !strict_subsequence(small, large) {
                    continue;
                }
                let claim = (
                    members[0].path,
                    members[0].declaration(),
                    members[1].declaration(),
                );
                if let Some((index, repeated)) = claimed.get_mut(&claim) {
                    // A single match already owns its cases. Move them into a set only when
                    // another row pair contributes to the same finding.
                    let cases = repeated.get_or_insert_with(|| {
                        std::mem::take(&mut findings[*index].cases)
                            .into_iter()
                            .collect()
                    });
                    cases.extend(members.iter().filter_map(|member| member.gate_case()));
                    continue;
                }
                claimed.insert(claim, (findings.len(), None));
                let message = format!(
                    "one test's {} behavior events are a strict ordered subset of the other's {}; the \
                     smaller test may add no coverage, but only review can confirm the larger test's \
                     extra observations make it worthless",
                    members[0].case.ordinary_events, members[1].case.ordinary_events
                );
                findings.push(over(Rule::SubsumedTest, severity, &members, message));
            }
        }
    }
    settle(findings, claimed);
    true
}

/// Matches in order with multiplicity, requiring a nonempty and strictly smaller trace.
fn strict_subsequence(small: &[u128], large: &[u128]) -> bool {
    let mut cursor = 0;
    for event in large {
        if cursor < small.len() && small[cursor] == *event {
            cursor += 1;
        }
    }
    cursor == small.len()
}
