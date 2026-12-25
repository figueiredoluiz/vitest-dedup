//! Scheduling and mutation facts from derived registration proofs.

use super::*;

/// A real parsed caller and its dependency files before batch planning.
struct ProofProject {
    root: tempfile::TempDir,
    path: PathBuf,
    source: String,
    parsed: crate::lang::Parsed,
    found: crate::inventory::Inventory,
    run: Run,
}

impl ProofProject {
    /// Parse the permanent oracle input with the same inventory the planner receives.
    fn new(caller: &str, source: &str, dependencies: &[(&str, &str)]) -> Self {
        let root = tempfile::tempdir().unwrap();
        for (name, content) in dependencies.iter().copied().chain([(caller, source)]) {
            fs::write(root.path().join(name), content).unwrap();
        }
        let path = root.path().join(caller);
        let parsed = crate::lang::parse(&path, source).unwrap();
        let mut run = Run::default();
        let found = crate::inventory::inventory(
            crate::inventory::Input::new(
                &path,
                source,
                &parsed,
                crate::inventory::Setting {
                    dialect: &DIALECT,
                    globals: false,
                    root: root.path(),
                    major: crate::framework::Formatting::Unknown,
                },
            ),
            &mut run.modules,
        );
        Self {
            root,
            path,
            source: source.to_owned(),
            parsed,
            found,
            run,
        }
    }

    /// Run the production planner over the current caller inventory.
    fn batch(&mut self) -> crate::corpus::runners::Batch {
        crate::corpus::runners::expand(
            crate::corpus::runners::Module {
                path: &self.path,
                source: &self.source,
                parsed: &self.parsed,
            },
            &self.found,
            Setting::vitest5(self.root.path()),
            &mut self.run,
        )
    }
}

/// Scheduling metadata follows selected derived callbacks.
#[test]
fn derived_handoff_scheduling_uses_selected_callbacks() {
    let factory = include_str!("../../../../fixtures/oracle/factory-proof-handoff/factory.ts");
    for (caller, safe) in [
        (
            include_str!("../../../../fixtures/oracle/factory-proof-handoff/async.test.ts"),
            false,
        ),
        (
            include_str!("../../../../fixtures/oracle/factory-proof-handoff/sync.test.ts"),
            true,
        ),
    ] {
        let mut project = ProofProject::new("case.test.ts", caller, &[("factory.ts", factory)]);
        let batch = project.batch();
        assert!(batch.refused.is_empty());
        assert_eq!(batch.calls.len(), 2);
        let invoked: Vec<_> = batch
            .calls
            .iter()
            .filter(|call| !call.tests.is_empty())
            .collect();
        assert_eq!(invoked.len(), 1);
        assert_eq!(invoked[0].tests.len(), 1);
        assert_eq!(invoked[0].scheduling_safe, safe);
    }
}

/// A completed supplier batch protects caller readers while retaining independent duplicates.
#[test]
fn derived_handoff_reaches_caller_mutation_analysis() {
    let source = include_str!("../../../../fixtures/oracle/factory-proof-handoff/local.test.ts");
    assert_unpromoted_caller_is_excluded(source);
    let mut project = ProofProject::new("local.test.ts", source, &[]);
    assert_eq!(project.found.escapes.len(), 1);
    // Exercise the consumer boundary after its supplier has discharged the escape precondition.
    // This modifies only the test inventory; production admission keeps the existing guard.
    project.found.escapes.clear();
    let batch = project.batch();
    assert!(batch.refused.is_empty());
    assert_eq!(batch.calls.len(), 2);
    assert_eq!(batch.mutation_sites.len(), 1);
    let corpus = read_promoted(&mut project, &batch);
    assert_eq!(corpus.tests.len(), 4, "{:?}", corpus.tests);
    let readers: Vec<_> = corpus
        .tests
        .iter()
        .filter(|case| {
            case.title
                .as_deref()
                .is_some_and(|title| title.starts_with("reader"))
        })
        .collect();
    assert_eq!(readers.len(), 2);
    assert!(
        readers
            .iter()
            .all(|case| case.exclusion == Some(Exclusion::OrderDependentState)),
        "{readers:?}"
    );
    assert_eq!(
        corpus
            .tests
            .iter()
            .filter(|case| case.exclusion.is_none())
            .count(),
        2
    );
    let outcome = owned_findings("local.test.ts", corpus);
    assert_eq!(
        outcome
            .findings
            .iter()
            .filter(|finding| finding.rule == Rule::DuplicateTest)
            .count(),
        1,
        "{:?}",
        outcome.findings
    );
}

fn assert_unpromoted_caller_is_excluded(source: &str) {
    let guarded = corpora(&[("local.test.ts", source)], &["local.test.ts"]).remove(0);
    assert_eq!(guarded.tests.len(), 8);
    assert!(guarded.tests.iter().all(|case| case.exclusion.is_some()));
    assert_rule_absent(
        owned_findings("local.test.ts", guarded),
        Rule::DuplicateTest,
    );
}

/// Rereads the caller with the batch's promoted registrations and private inventory.
fn read_promoted(project: &mut ProofProject, batch: &crate::corpus::runners::Batch) -> FileCorpus {
    let sites = project
        .found
        .sites
        .iter()
        .filter(|site| {
            matches!(
                site.kind,
                crate::inventory::SiteKind::Registers(crate::framework::Registers::Test)
            )
        })
        .map(|site| site.node)
        .collect();
    let registrations = batch.calls.iter().map(|call| call.call).collect();
    batch.promote_inventory(&project.parsed, &mut project.found);
    let frame = crate::corpus::runners::Frame {
        diagnostic_only: false,
        mutation_sites: Default::default(),
        inventory: Some(Box::new(project.found.clone())),
        function: project.parsed.tree.root(),
        bindings: Default::default(),
        values: Default::default(),
        sites,
        registrations,
        inert_statements: batch.inert_statements.clone(),
        derived: Default::default(),
    };
    crate::corpus::read_parsed(
        crate::corpus::runners::Module {
            path: &project.path,
            source: &project.source,
            parsed: &project.parsed,
        },
        Setting::vitest5(project.root.path()),
        &mut project.run,
        Some(frame),
    )
    .unwrap()
}
