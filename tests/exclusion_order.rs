//! Equal-weight exclusion details retain the earliest paths at the actual cap.
use vitest_dedup::exclusions::{ExclusionCollector, MAX_EXCLUDED_FILES};
use vitest_dedup::model::{ExcludedFile, ExclusionReason};

/// Both insertion directions choose the same exact light entries; counts retain the omitted row.
#[test]
fn equal_weight_details_use_the_documented_path_tie_break() {
    for reverse in [false, true] {
        let mut paths = (0..=MAX_EXCLUDED_FILES).collect::<Vec<_>>();
        if reverse {
            paths.reverse();
        }
        let mut collector = ExclusionCollector::default();
        for index in paths {
            collector.record(ExcludedFile {
                path: format!("owned-{index:05}.test.ts").into(),
                reason: ExclusionReason::UnresolvedContext,
                other_reasons: vec![],
                detail: "owned uncertainty".into(),
                tests_excluded: 1,
                tests_total: 1,
            });
        }
        let (details, summary) = collector.finish();
        let expected = (0..MAX_EXCLUDED_FILES)
            .map(|i| std::path::PathBuf::from(format!("owned-{i:05}.test.ts")))
            .collect::<Vec<_>>();
        assert_eq!(details.len(), MAX_EXCLUDED_FILES);
        assert_eq!(
            details
                .iter()
                .map(|file| file.path.clone())
                .collect::<Vec<_>>(),
            expected
        );
        assert_eq!(summary.files, MAX_EXCLUDED_FILES + 1);
        assert_eq!(summary.tests, MAX_EXCLUDED_FILES + 1);
        assert_eq!(summary.omitted, 1);
    }
}
