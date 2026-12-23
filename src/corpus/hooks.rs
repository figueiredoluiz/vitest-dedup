//! Owned hook declarations and distinct, proven lifecycle chains.

mod declarations;
mod scopes;

use super::{runners::ImportedHook, TestCase};
use crate::framework::{Chain, Dialect, HookTiming, Registers};
use crate::inventory::{Inventory, Label, Site, SiteKind};
use crate::lang::{NodeId, Parsed};
use crate::model::Span;
use crate::normal::{Normalizer, Structure};
use declarations::{witnessing_calls, Declarations};
use scopes::{table_rows, ScopeProof};

/// One hook declaration, retained even when its body cannot license a redundancy claim.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hook {
    /// The helper file that owns this declaration, when it was registered through a proven runner.
    /// Local declarations use the surrounding corpus file's path.
    pub path: Option<std::path::PathBuf>,
    /// Caller files whose registrations cause this hook to execute. Local hooks have none.
    pub registration_files: Vec<std::path::PathBuf>,
    /// The registering call, in report coordinates.
    pub span: Span,
    /// Its lifecycle phase.
    pub timing: HookTiming,
    /// The adapter's name for this phase.
    pub label: &'static str,
    /// The containing suite callback's start, or the file scope.
    pub scope: Option<u32>,
    /// Proven nonempty idempotent effects; no proof remains an intervening barrier.
    pub key: Option<String>,
}

/// One file's hook population; shared chains are stored once rather than copied per test or row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hooks {
    /// Declarations in source order.
    pub declarations: Vec<Hook>,
    /// Indices into declarations, in outer-to-inner registration order.
    pub chains: Vec<Vec<usize>>,
}

/// The owned source, inventory, and suite structure for one hook population.
pub(super) struct Input<'a> {
    pub parsed: &'a Parsed,
    pub found: &'a Inventory,
    pub structure: &'a Structure,
    pub dialect: &'a Dialect,
    pub source: &'a str,
}

/// The runner's admitted calls and the scheduling proof for the file.
pub(super) struct Expansions<'a> {
    pub hooks: &'a [ImportedHook],
    pub tests: &'a [NodeId],
    pub admitted_calls: &'a [NodeId],
    pub scheduling_safe: bool,
}

/// Collects chains only for ordinary, comparable tests under scopes closed to unknown registration.
pub(super) fn collect(
    input: Input<'_>,
    tests: &[TestCase],
    normalizer: &mut Normalizer<'_>,
    expansions: Expansions<'_>,
) -> Hooks {
    if !eligible(&input, expansions.hooks.len()) {
        return Hooks::default();
    }
    let tree = &input.parsed.tree;
    let sites = input
        .found
        .sites
        .iter()
        .map(|site| (site.node, site))
        .collect();
    let (tables, dead) = table_rows(input.found, input.structure, input.parsed, normalizer);
    let proof = ScopeProof {
        tree,
        sites: &sites,
        normalizer,
        admitted_calls: expansions.admitted_calls,
        tables: &tables,
    };
    if std::iter::once(None)
        .chain(input.structure.suites.keys().copied().map(Some))
        .any(|scope| !scope.is_some_and(|scope| dead.contains(&scope)) && !proof.closed(scope))
    {
        return Hooks::default();
    }
    let declarations = Declarations::collect(&input, &dead, normalizer, &expansions);
    let calls = witnessing_calls(&input.found.sites, tests).chain(expansions.tests.iter().copied());
    let chains = declarations.chains(calls, normalizer);
    Hooks {
        declarations: declarations.hooks,
        chains,
    }
}

/// A pair requires two declarations and a controlled load and scheduling environment.
fn eligible(input: &Input<'_>, imported: usize) -> bool {
    input
        .found
        .sites
        .iter()
        .filter(|site| matches!(site.kind, SiteKind::Registers(Registers::Hook(_))))
        .count()
        + imported
        >= 2
        && input.found.loads.is_empty()
        && !input.found.sites.iter().any(|site| {
            site.chain.iter().any(|member| {
                matches!(
                    input.dialect.chain_member(member),
                    Some(Chain::Focus | Chain::Concurrent)
                )
            })
        })
}

/// A branch, loop or indirect callback cannot establish that two registrations both execute.
fn uncertain(site: &Site) -> bool {
    site.labels
        .iter()
        .any(|label| !matches!(label, Label::RegistrationBody))
}

#[cfg(test)]
mod tests {
    use super::scopes::TableRows;
    use super::*;
    use std::collections::{HashMap, HashSet};

    /// Checks population and dead-scope counts before reading the single proof.
    fn assert_population(
        tables: &HashMap<NodeId, TableRows>,
        dead: &HashSet<NodeId>,
        count: usize,
    ) {
        assert_eq!(tables.len(), 1);
        assert_eq!(dead.len(), usize::from(count == 0));
        assert_eq!(
            *tables.values().next().unwrap(),
            if count == 0 {
                TableRows::Empty
            } else {
                TableRows::Populated
            }
        );
    }

    /// Hook population proofs never allocate rows, including repeated reads of large tables.
    #[test]
    fn hook_population_reads_do_not_materialize_table_rows() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("hooks.test.ts");
        let owned = include_str!("../../fixtures/oracle/table-cutoff-registration/hooks.test.ts");
        for count in [0, 1, 128] {
            let rows = std::iter::repeat_n("1", count)
                .collect::<Vec<_>>()
                .join(",");
            let source = owned.replace("[1, 2]", &format!("[{rows}]"));
            let parsed = crate::lang::parse(&path, &source).unwrap();
            let dialect = &crate::framework::vitest::DIALECT;
            let found = crate::inventory::inventory(
                crate::inventory::Input::new(
                    &path,
                    &source,
                    &parsed,
                    crate::inventory::Setting {
                        dialect,
                        globals: false,
                        root: root.path(),
                        major: crate::framework::Formatting::Vitest5,
                    },
                ),
                &mut crate::inventory::Modules::default(),
            );
            let structure = Structure::of(&parsed, &found);
            let exports = crate::normal::Exports::default();
            let mut normalizer = Normalizer::new(
                &path,
                &parsed,
                crate::normal::Setting {
                    dialect,
                    root: root.path(),
                    exports: &exports,
                    formatting: crate::framework::Formatting::Vitest5,
                },
                &structure,
            );
            for _ in 0..2 {
                let (tables, dead) = table_rows(&found, &structure, &parsed, &mut normalizer);
                assert_population(&tables, &dead, count);
                assert_eq!(normalizer.materialized_table_rows.get(), 0, "{count}");
            }
        }
    }
}
