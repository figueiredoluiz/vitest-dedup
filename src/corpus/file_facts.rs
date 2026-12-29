//! Inventory and structural facts prepared before any case is normalized.

mod ownership;

use super::{inventory, lang, runners, NodeId, Registers, Run, Setting, Site, SiteKind, Structure};
use crate::lang::Parsed;
use std::collections::{HashMap, HashSet};

pub(super) struct Prepared {
    pub found: inventory::Inventory,
    pub expanded: runners::Batch,
    pub structure: Structure,
    pub returning: HashSet<NodeId>,
    pub members: HashMap<NodeId, NodeId>,
    pub admitted: HashSet<NodeId>,
    pub manifest_refused: bool,
}

impl Prepared {
    /// Select direct registrations, excluding templates executed by the runner planner.
    pub fn direct_test_sites(&self, benchmarks: bool) -> impl Iterator<Item = &Site> {
        self.found.sites.iter().filter(move |site| {
            (site.kind == SiteKind::Registers(Registers::Test)
                || (benchmarks && site.kind == SiteKind::Registers(Registers::Bench)))
                && !self.expanded.templates.contains(&site.node)
        })
    }

    /// Iterate suite declarations in inventory order, including those later proved empty.
    pub fn suite_sites(&self) -> impl Iterator<Item = &Site> {
        self.found
            .sites
            .iter()
            .filter(|site| site.kind == SiteKind::Registers(Registers::Suite))
    }

    /// Admit benchmarks only when enabled and every benchmark chain is supported.
    pub fn benchmarks(&self, setting: Setting<'_>) -> bool {
        // A benchmark member unsupported by the dialect prevents collection of the file.
        setting.benchmarks
            && self.found.sites.iter().all(|site| {
                site.kind != SiteKind::Registers(Registers::Bench)
                    || setting.dialect.bench_chain_exists(&site.chain)
            })
    }
}

/// Preserve module-wide mutation facts before restricting sites to an invocation.
pub(super) fn read(
    module: runners::Module<'_>,
    setting: Setting<'_>,
    run: &mut Run,
    frame: Option<&runners::Frame>,
) -> Prepared {
    let parsed = module.parsed;
    let mut found = read_inventory(module, setting, run, frame);
    // The inventory resolved every import the file makes: a package manifest one of them needed
    // and the bounded reader refused leaves every test of the file unresolved.
    let manifest_refused = frame.is_none() && lang::take_manifest_refusal();
    if let Some(frame) = frame {
        frame.promote_inventory(parsed, &mut found);
    }
    let expanded = if frame.is_none() && found.import_limit.is_none() {
        runners::expand(module, &found, setting, run)
    } else {
        runners::Batch::default()
    };
    expanded.promote_inventory(parsed, &mut found);
    // Instantiation selects registrations, but every callback in the module still contributes
    // mutation facts used to reject order-dependent comparisons.
    let structure = ownership::Input {
        module,
        setting,
        run,
        frame,
    }
    .structure(&found, &expanded);
    let returning = returning_functions(parsed);
    // Registrations through a test function's member (`test.describe`), by call.
    let members: HashMap<NodeId, NodeId> = found
        .sites
        .iter()
        .filter_map(|site| Some((site.node, site.member?)))
        .collect();
    if let Some(frame) = frame {
        found.sites.retain(|site| frame.sites.contains(&site.node));
        found.loads.clear();
        found.escapes.clear();
    }
    let admitted = admitted(&expanded, frame);
    Prepared {
        found,
        expanded,
        structure,
        returning,
        members,
        admitted,
        manifest_refused,
    }
}

/// A completed expansion and the selected frame share the same registration authority.
fn admitted(expanded: &runners::Batch, frame: Option<&runners::Frame>) -> HashSet<NodeId> {
    let mut admitted: HashSet<_> = expanded
        .calls
        .iter()
        .map(|expansion| expansion.call)
        .collect();
    if let Some(frame) = frame {
        admitted.extend(frame.registrations.iter().copied());
    }
    admitted
}

/// Use the planner's reserved inventory copy when available, otherwise read the module inventory.
fn read_inventory(
    module: runners::Module<'_>,
    setting: Setting<'_>,
    run: &mut Run,
    frame: Option<&runners::Frame>,
) -> inventory::Inventory {
    let runners::Module {
        path,
        source,
        parsed,
    } = module;
    if let Some(found) = frame.and_then(|frame| frame.inventory.as_ref()) {
        // The planner reserves this private copy before handing over an invocation frame.
        (**found).clone()
    } else {
        inventory::inventory(
            inventory::Input::new(
                path,
                source,
                parsed,
                inventory::Setting {
                    dialect: setting.dialect,
                    globals: setting.globals,
                    root: setting.root,
                    major: setting.formatting,
                },
            ),
            &mut run.modules,
        )
    }
}

/// Functions holding a `return` of their own: a `let` read in a suite callback such a function
/// registers may see a value the function never finished writing.
fn returning_functions(parsed: &Parsed) -> HashSet<NodeId> {
    parsed
        .tree
        .nodes()
        .filter(|&node| parsed.tree.kind(node) == "ReturnStatement")
        .filter_map(|node| {
            parsed
                .tree
                .ancestors(node)
                .find(|&up| parsed.tree.is_function(up))
        })
        .collect()
}
