//! Classification of configuration refusals grouped by path.

use super::*;
use crate::model::IncompleteCauses;

/// Coalescing reads at one config path preserves the strict-limits signal in every cause combination.
#[test]
fn traversal_cause_survives_grouped_config_errors() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    let config = TsconfigGap::Unreadable(root.join("tsconfig.json"));
    for (self_reference, traversal_limited, expected_fix) in [
        (false, false, TSCONFIG_UNREADABLE_FIX),
        (true, false, TSCONFIG_SELF_REFERENCE_FIX),
        (false, true, TSCONFIG_TRAVERSAL_FIX),
        (true, true, TSCONFIG_TRAVERSAL_FIX),
    ] {
        let details = TsconfigGapDetails {
            unresolved_imports: 2,
            self_reference,
            traversal_limited,
        };
        let causes = IncompleteCauses {
            missing_prerequisites: assess_gaps(
                root,
                std::iter::once((&config, details)),
                &BTreeMap::new(),
            ),
            ..IncompleteCauses::default()
        };
        assert_eq!(causes.missing_prerequisites.len(), 1);
        let entry = &causes.missing_prerequisites[0];
        assert_eq!(entry.unresolved_imports, 2);
        assert!(causes.failed_reads());
        assert_eq!(
            (causes.hit_limits(), entry.fix.as_str()),
            (traversal_limited, expected_fix)
        );
    }
}
