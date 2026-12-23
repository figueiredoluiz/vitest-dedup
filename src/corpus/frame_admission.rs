//! Plan registration frames from proved table populations before allocating row values.

use super::{
    inventory, normal, runners, table_frames, Dialect, NodeId, Normalizer, Registers, Setting,
    Site, SiteKind, Structure, MAX_TABLE_CASES_PER_FILE,
};
use crate::lang::Tree;
use std::collections::HashMap;

pub(super) struct Populations {
    rows: HashMap<NodeId, Option<usize>>,
}

impl Populations {
    /// A missing entry is a non-table suite, while an unread table has an unknown population.
    pub(super) fn read(
        tree: &Tree,
        found: &inventory::Inventory,
        dialect: &Dialect,
        normalizer: &mut Normalizer<'_>,
    ) -> Self {
        let suite_populations: HashMap<NodeId, Option<usize>> = found
            .sites
            .iter()
            .filter(|site| site.kind == SiteKind::Registers(Registers::Suite))
            .filter_map(|site| {
                let callee = tree.child(site.node, "callee")?;
                let (modifiers, count) =
                    normalizer.modifiers_with_row_limit(callee, site.member, 0);
                let rows = count.or_else(|| modifiers.rows.map(|rows| rows.len()));
                (rows.is_some() || is_table(dialect, site)).then_some((site.node, rows))
            })
            .collect();
        Self {
            rows: suite_populations,
        }
    }

    /// Look up the table population of the call associated with this callback scope.
    fn rows(&self, structure: &Structure, scope: &NodeId) -> Option<Option<usize>> {
        self.rows.get(structure.suites.get(scope)?).copied()
    }

    /// A proved empty enclosing table prevents registration regardless of local population.
    pub(super) fn registration(
        &self,
        structure: &Structure,
        normalizer: &mut Normalizer<'_>,
        node: NodeId,
    ) -> normal::Population {
        if normalizer.suites_around(node).is_some_and(|scopes| {
            scopes
                .iter()
                .any(|scope| self.rows(structure, scope) == Some(Some(0)))
        }) {
            normal::Population::Known(0)
        } else {
            normalizer.population(node)
        }
    }
}

pub(super) struct Input<'a> {
    pub module: runners::Module<'a>,
    pub found: &'a inventory::Inventory,
    pub structure: &'a Structure,
    pub populations: &'a Populations,
    pub invocation: Option<&'a runners::Frame>,
    pub setting: Setting<'a>,
}

pub(super) enum Plan<'a> {
    Unregistered,
    EmptyTable,
    Frames(Frames<'a>),
}

pub(super) struct Runtime<'a> {
    pub exports: &'a normal::Exports,
    pub tables: &'a mut table_frames::TableWork,
}

pub(super) struct Frames<'a> {
    pub base_population: normal::Population,
    pub callee: Option<NodeId>,
    pub derived: Option<&'a normal::Modifiers>,
    pub enclosing_rows: Option<usize>,
    pub suite_frames: Vec<table_frames::Frame>,
}

struct Demand<'a> {
    child_count: Option<usize>,
    enclosing_rows: Option<usize>,
    enclosing_scopes: Option<Vec<NodeId>>,
    input: &'a Input<'a>,
}

impl Input<'_> {
    /// Classify absent and empty registrations, checking the case bound before allocating frames.
    pub(super) fn plan(
        &self,
        site: &Site,
        normalizer: &mut Normalizer<'_>,
        runtime: Runtime<'_>,
    ) -> Plan<'_> {
        let base_population = self
            .populations
            .registration(self.structure, normalizer, site.node);
        if base_population == normal::Population::Known(0) {
            return Plan::Unregistered;
        }
        let callee = self.callee(site);
        let derived = self.invocation.and_then(|f| f.derived.get(&site.node));
        let child_count = match derived {
            Some(modifiers) => modifiers.rows.as_ref().map(Vec::len),
            None if is_table(self.setting.dialect, site) => callee.and_then(|callee| {
                let (modifiers, count) =
                    normalizer.modifiers_with_row_limit(callee, site.member, 0);
                count.or_else(|| modifiers.rows.map(|rows| rows.len()))
            }),
            None => None,
        };
        if child_count == Some(0) {
            return Plan::EmptyTable;
        }
        let remaining_cases = MAX_TABLE_CASES_PER_FILE - runtime.tables.cases_used;
        let demand = Demand::at(self, site.node, normalizer, child_count);
        let suite_frames = if demand.exceeds(is_table(self.setting.dialect, site), remaining_cases)
        {
            vec![table_frames::Frame {
                proven: false,
                over_limit: true,
                ..table_frames::Frame::default()
            }]
        } else {
            self.materialize(site.node, runtime)
        };
        Plan::Frames(Frames {
            base_population,
            callee,
            derived,
            enclosing_rows: demand.enclosing_rows,
            suite_frames,
        })
    }

    /// Inventory proved the call. Resolve a literal sequence to the selected bare test binding.
    fn callee(&self, site: &Site) -> Option<NodeId> {
        let tree = &self.module.parsed.tree;
        let callee = tree.child(site.node, "callee")?;
        if site.kind == SiteKind::Registers(Registers::Test) && site.chain.is_empty() {
            return Some(
                tree.literal_sequence_result(callee)
                    .filter(|&result| tree.kind(result) == "Identifier")
                    .unwrap_or(callee),
            );
        }
        Some(callee)
    }

    /// Read supported enclosing frames against the shared table work allowance.
    fn materialize(&self, node: NodeId, runtime: Runtime<'_>) -> Vec<table_frames::Frame> {
        let runners::Module { path, parsed, .. } = self.module;
        let setting = self.setting;
        table_frames::around(
            path,
            parsed,
            self.structure,
            normal::Setting {
                dialect: setting.dialect,
                root: setting.root,
                exports: runtime.exports,
                formatting: setting.formatting,
            },
            table_frames::Request {
                node,
                comparison_rows: 0,
            },
            self.found,
            runtime.tables,
        )
    }
}

impl<'a> Demand<'a> {
    /// Combine enclosing row counts, retaining uncertainty if any table population is unknown.
    fn at(
        input: &'a Input<'a>,
        node: NodeId,
        normalizer: &Normalizer<'_>,
        child_count: Option<usize>,
    ) -> Self {
        let enclosing_scopes = normalizer.suites_around(node);
        let enclosing_rows = enclosing_scopes.as_ref().and_then(|scopes| {
            scopes
                .iter()
                .filter_map(|scope| input.populations.rows(input.structure, scope))
                .try_fold(1usize, |count, rows| Some(count.saturating_mul(rows?)))
        });
        Self {
            child_count,
            enclosing_rows,
            enclosing_scopes,
            input,
        }
    }

    /// Detect table ancestry even when the table's row count is unknown.
    fn has_table_parent(&self) -> bool {
        self.enclosing_scopes.as_ref().is_some_and(|scopes| {
            scopes.iter().any(|scope| {
                self.input
                    .populations
                    .rows(self.input.structure, scope)
                    .is_some()
            })
        })
    }

    /// Check whether known child or enclosing populations already exhaust the allowance.
    fn exceeds(&self, table: bool, remaining_cases: usize) -> bool {
        let known_cases = self
            .child_count
            .or_else(|| (!table && self.has_table_parent()).then_some(1));
        self.child_count
            .is_some_and(|count| count > remaining_cases)
            || self.enclosing_rows.is_some_and(|parents| {
                known_cases.is_some_and(|rows| parents.saturating_mul(rows) > remaining_cases)
            })
            || (remaining_cases == 0
                && self.enclosing_rows.is_some_and(|rows| rows > 0)
                && self.has_table_parent())
    }
}

/// Classify a table using the dialect's interpretation of the recorded registration chain.
pub(super) fn is_table(dialect: &Dialect, site: &Site) -> bool {
    site.chain.iter().any(|member| {
        matches!(
            dialect.chain_member(member),
            Some(crate::framework::Chain::Table(_))
        )
    })
}
