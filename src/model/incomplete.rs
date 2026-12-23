//! Incomplete-run detection and ordered diagnostics.

use super::{IncompleteCauses, MissingPrerequisite};

impl IncompleteCauses {
    /// Whether any cause fired. This is the flag every report and `--fail-on-incomplete` read.
    ///
    /// Written by destructuring so that adding a field without deciding whether it makes a run
    /// incomplete is a compile error rather than a cause that silently never counts -- the same
    /// guard [`crate::memory`] uses, and for the same reason.
    #[must_use]
    pub fn any(&self) -> bool {
        let Self {
            discovery_failed,
            project_config_degraded,
            nothing_read,
            files_too_large,
            files_unreadable,
            files_partially_read,
            files_globals_undetermined,
            unresolved_contexts,
            pair_budget_exhausted,
            hook_scan_exhausted,
            binding_scan_exhausted,
            table_expansion_exhausted,
            files_over_memory_budget,
            findings_truncated,
            withheld_unchanged,
            missing_prerequisites,
        } = self;
        [
            *discovery_failed,
            *project_config_degraded,
            *nothing_read,
            !missing_prerequisites.is_empty(),
            *pair_budget_exhausted,
            *hook_scan_exhausted,
            *binding_scan_exhausted,
            *table_expansion_exhausted,
            *files_too_large > 0,
            *files_unreadable > 0,
            *files_partially_read > 0,
            *files_globals_undetermined > 0,
            *unresolved_contexts > 0,
            *files_over_memory_budget > 0,
            *findings_truncated > 0,
            *withheld_unchanged > 0,
        ]
        .contains(&true)
    }

    /// The prose banner every renderer prints, one sentence per cause that fired,
    /// largest-blast-radius first.
    ///
    /// Ordered so the first line is the one most likely to explain a surprising report: nothing
    /// analyzed at all, then a short file list, then the hard limits (which mean the tool was
    /// genuinely undersized and the old banner claimed unconditionally), then per-file and
    /// per-test coverage gaps. Every sentence carries its own number, because "some tests could
    /// not be compared" and "1,729 tests could not be compared" prompt different actions.
    #[must_use]
    pub fn reasons(&self) -> Vec<String> {
        let mut reasons = Vec::new();
        self.push_discovery_reasons(&mut reasons);
        self.push_budget_reasons(&mut reasons);
        self.push_coverage_reasons(&mut reasons);
        reasons
    }

    /// Append discovery and prerequisite failures before bounded-work diagnostics.
    fn push_discovery_reasons(&self, reasons: &mut Vec<String>) {
        if self.nothing_read {
            reasons.push(
                "every discovered file failed to read, so nothing was analyzed at all".to_string(),
            );
        }
        if self.discovery_failed {
            reasons.push(
                "directory traversal failed, so files may be missing from this run entirely"
                    .to_string(),
            );
        }
        if self.project_config_degraded {
            reasons.push(
                "a Vitest project's configuration could not be read well enough to scope \
                 discovery, so a file that should have been analyzed may have been set aside"
                    .to_string(),
            );
        }
        reasons.extend(
            self.missing_prerequisites
                .iter()
                .map(MissingPrerequisite::sentence),
        );
    }

    /// Append analyzer work and presentation limits in their established order.
    fn push_budget_reasons(&self, reasons: &mut Vec<String>) {
        if self.pair_budget_exhausted {
            reasons.push(
                "a rule work budget ran out before comparison or coverage finished".to_string(),
            );
        }
        if self.hook_scan_exhausted {
            reasons.push(
                "the `redundant-hook` scan budget ran out before every hook chain had been \
                 inspected"
                    .to_string(),
            );
        }
        if self.binding_scan_exhausted {
            reasons.push(
                "a file's binding allowance ran out before trace comparisons finished".to_string(),
            );
        }
        if self.files_over_memory_budget > 0 {
            reasons.push(format!(
                "{} file(s) were not analyzed because the memory budget was reached",
                self.files_over_memory_budget
            ));
        }
        if self.table_expansion_exhausted {
            reasons.push(
                "a file reached its table expansion allowance; skipped rows have unverified inputs"
                    .to_string(),
            );
        }
        if self.findings_truncated > 0 {
            reasons.push(format!(
                "{} finding(s) were dropped by the display cap",
                self.findings_truncated
            ));
        }
    }

    /// Append per-file and per-test coverage gaps after global failures and limits.
    fn push_coverage_reasons(&self, reasons: &mut Vec<String>) {
        if self.unresolved_contexts > 0 {
            reasons.push(format!(
                "{} test(s) were excluded from comparison because their context could not be \
                 resolved",
                self.unresolved_contexts
            ));
        }
        if self.files_partially_read > 0 {
            reasons.push(format!(
                "{} file(s) could not be read in full",
                self.files_partially_read
            ));
        }
        if self.files_unreadable > 0 {
            reasons.push(format!(
                "{} file(s) were skipped because reading them failed",
                self.files_unreadable
            ));
        }
        if self.files_too_large > 0 {
            reasons.push(format!(
                "{} file(s) were skipped for exceeding the source-size limit",
                self.files_too_large
            ));
        }
        if self.files_globals_undetermined > 0 {
            reasons.push(format!(
                "{} file(s) had an undetermined `globals` setting and were analyzed as `globals: \
                 false`, so an in-source test there may have been missed",
                self.files_globals_undetermined
            ));
        }
        if self.withheld_unchanged > 0 {
            reasons.push(format!(
                "{} finding(s) lying entirely within unchanged files were withheld",
                self.withheld_unchanged
            ));
        }
    }
}
