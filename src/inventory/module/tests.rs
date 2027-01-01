use super::*;
use crate::inventory::{ImportLimitKind, ImportWork, Input, MAX_LINKED_SUMMARY_BYTES};

const LINKED_FIXTURE: &str =
    include_str!("../../../fixtures/oracle/linked-summary-budget/run.test.ts");

/// Parse the owned runtime case, optionally varying the source while reusing its helper inputs.
fn linked_fixture<T>(source: &str, read: impl FnOnce(Input<'_>) -> T) -> T {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/oracle/linked-summary-budget");
    let path = root.join("run.test.ts");
    let parsed = crate::lang::parse(&path, source).unwrap();
    assert_eq!(parsed.parse_errors, 0);
    read(Input::new(
        &path,
        source,
        &parsed,
        Setting {
            root: &root,
            dialect: &crate::framework::vitest::DIALECT,
            globals: false,
            major: Formatting::Unknown,
        },
    ))
}

/// Measure the charge for two links sharing the same names so the boundary is platform-independent.
fn repeated_link_bytes(source: &str) -> usize {
    linked_fixture(source, |input| {
        let mut module = Module::new(&input);
        let mut modules = Modules::default();
        module.initialize_bindings();
        module.collect_links(&mut ExportLookup {
            modules: &mut modules,
            imports: &mut ProjectImports::default(),
            depth: 0,
        });
        assert_eq!(module.linked.len(), 2);
        assert!(modules.work.refusal.is_none());
        modules.work.linked_summary_bytes
    })
}

/// Simulate an active ancestor and return the reading and the last recorded lookup.
fn with_ancestor_link_bytes(
    source: &str,
    modules: &mut Modules,
    bytes: usize,
) -> (Inventory, Option<PathBuf>) {
    modules.work = ImportWork {
        linked_summary_bytes: bytes,
        ..ImportWork::default()
    };
    let mut imports = ProjectImports::default();
    let found = linked_fixture(source, |input| analyse(&input, modules, 0, &mut imports).0);
    assert_eq!(modules.work.linked_summary_bytes, bytes);
    (found, imports.last_resolved)
}

/// Repeated spellings fit at the exact allowance. A second table must fit independently,
/// including when the module is already cached, and a refusal ends the remaining lookups.
#[test]
fn linked_summary_limit_counts_distinct_tables_and_keeps_earlier_registrations() {
    let repeated = LINKED_FIXTURE.replace("./second", "././first");
    assert_ne!(repeated, LINKED_FIXTURE);
    let allowance = repeated_link_bytes(&repeated);
    assert!(allowance > 0);
    let ancestor_bytes = MAX_LINKED_SUMMARY_BYTES - allowance;
    let mut warm = Modules::default();
    let (shared, _) = with_ancestor_link_bytes(&repeated, &mut warm, ancestor_bytes);
    assert!(!shared.imports_limited);
    assert_eq!(shared.sites.len(), 3);
    let (full, _) = with_ancestor_link_bytes(LINKED_FIXTURE, &mut warm, 0);
    assert!(!full.imports_limited);
    assert_eq!(full.sites.len(), 3);

    let later = "import './first'\nfirst('first helper'";
    let source = LINKED_FIXTURE.replace("first('first helper'", later);
    assert_ne!(source, LINKED_FIXTURE);
    for (modules, analyses) in [(&mut Modules::default(), 2), (&mut warm, 0)] {
        let (found, last_resolved) = with_ancestor_link_bytes(&source, modules, ancestor_bytes);
        assert!(found.imports_limited);
        let limit = found.import_limit.unwrap();
        assert_eq!(limit.kind, ImportLimitKind::LinkedSummaryBytes);
        assert_eq!(limit.module, Path::new("second.ts"));
        assert_eq!(limit.depth, 1);
        assert_eq!(limit.analyses, analyses);
        assert!(last_resolved.unwrap().ends_with("second.ts"));
        assert_eq!(found.sites.len(), 2);
        let titles: BTreeSet<_> = found
            .sites
            .iter()
            .filter_map(|site| site.title.as_deref())
            .collect();
        assert_eq!(titles, BTreeSet::from(["direct control", "first helper"]));
    }
}

/// A nested barrel uses the allowance already spent by its importer, even on a cache hit.
#[test]
fn nested_linked_summary_limit_keeps_ancestral_charges() {
    let repeated = LINKED_FIXTURE.replace("./second", "././first");
    let ancestor_bytes = MAX_LINKED_SUMMARY_BYTES - repeated_link_bytes(&repeated);
    let source = LINKED_FIXTURE.replace("./second", "./barrel");
    assert_ne!(source, LINKED_FIXTURE);
    let mut modules = Modules::default();
    let (found, _) = with_ancestor_link_bytes(&source, &mut modules, ancestor_bytes);
    let limit = found.import_limit.unwrap();
    assert_eq!(limit.kind, ImportLimitKind::LinkedSummaryBytes);
    assert_eq!(limit.module, Path::new("first.ts"));
    assert_eq!(limit.depth, 2);
    assert_eq!(found.sites.len(), 2);

    // The parent's completed leaf remains reusable. Its partial barrel must be read again.
    let (found, _) = with_ancestor_link_bytes(&source, &mut modules, 0);
    assert!(!found.imports_limited);
    assert_eq!(found.sites.len(), 3);
    assert_eq!(modules.work.analyses, 1);
}

#[test]
fn forwarded_load_events_keep_exact_producers_until_the_limit() {
    let paths: Vec<_> = (0..MAX_TRACKED_PROVIDERS)
        .map(|index| PathBuf::from(format!("provider-{index}.js")))
        .collect();
    let mut events = Some(BTreeSet::new());
    forward_load_events(&mut events, Some(&paths));
    forward_load_events(&mut events, Some(&paths[..1]));
    assert_eq!(events, Some(paths.into_iter().collect()));

    let overflow = [PathBuf::from("overflow.js"), PathBuf::from("later.js")];
    forward_load_events(&mut events, Some(&overflow));
    assert_eq!(events, None);
    insert_load_event(&mut events, Path::new("later.js"));
    assert_eq!(events, None);
}

#[test]
fn an_opaque_forwarded_load_invalidates_exact_producers() {
    let mut events = Some(BTreeSet::from([PathBuf::from("provider.js")]));
    forward_load_events(&mut events, None);
    assert_eq!(events, None);
}
