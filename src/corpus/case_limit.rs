//! Shared case and operand allowances for one file's registrations.

use super::{normal, table_frames, Exclusion, NodeId, Normalizer, TestCase};
use crate::lang::{operands::OperandProof, Parsed};
use std::collections::HashMap;

pub(super) struct Allowance<'a> {
    operand_proof: OperandProof<'a>,
    completed_registrations: HashMap<NodeId, bool>,
}

pub(super) struct Input<'a> {
    pub site: NodeId,
    pub population: normal::Population,
    pub enclosing_rows: Option<usize>,
    pub suite_frame: &'a table_frames::Frame,
    pub frames_remaining: usize,
    pub table_rows: Option<&'a [normal::TableRow]>,
    pub refused_rows: Option<usize>,
    pub is_table: bool,
    pub remaining_cases: usize,
}

pub(super) enum Limit {
    Fits,
    Capped {
        omitted_frames: Option<usize>,
        instances: Option<usize>,
    },
}

impl Limit {
    /// Return the exact omitted suite population when the suite expansion hit its cap.
    pub(super) fn omitted_frames(&self) -> Option<usize> {
        match self {
            Self::Fits => None,
            Self::Capped { omitted_frames, .. } => *omitted_frames,
        }
    }

    /// Whether the registration must be represented by an expansion limit marker.
    pub(super) fn capped(&self) -> bool {
        matches!(self, Self::Capped { .. })
    }

    /// Attach the limit marker, using one instance when the population is unknown.
    pub(super) fn apply(self, record: &mut TestCase) {
        if let Self::Capped { instances, .. } = self {
            record.exclusion = Some(Exclusion::TableCaseLimit);
            if instances.is_none() {
                record.iterations = 1;
            }
            record.table_instances = Some(instances.unwrap_or(1));
        }
    }
}

impl<'a> Allowance<'a> {
    /// Share one operand budget and completed-registration cache across the file.
    pub(super) fn new(parsed: &'a Parsed, operand_work_left: usize) -> Self {
        Self {
            operand_proof: OperandProof::new(parsed, operand_work_left),
            completed_registrations: HashMap::new(),
        }
    }

    /// Charge materialized cases once or compute the capped population from complete proofs.
    pub(super) fn reserve(
        &mut self,
        input: Input<'_>,
        normalizer: &mut Normalizer<'_>,
        tables: &mut table_frames::TableWork,
    ) -> Limit {
        let Input {
            suite_frame,
            enclosing_rows,
            frames_remaining,
            table_rows,
            refused_rows,
            is_table,
            remaining_cases,
            ..
        } = input;
        let expanded_suite_row = !suite_frame.rows.is_empty() && enclosing_rows.is_some();
        let table_cases = table_rows.map_or(usize::from(expanded_suite_row), <[_]>::len);
        let child_rows = refused_rows
            .or_else(|| table_rows.map(<[_]>::len))
            .or_else(|| (!is_table).then_some(1));
        let omitted_frames = suite_frame.over_limit.then_some(enclosing_rows).flatten();
        if !suite_frame.over_limit && refused_rows.is_none() && table_cases <= remaining_cases {
            tables.cases_used += table_cases;
            return Limit::Fits;
        }
        let frames = omitted_frames.unwrap_or(frames_remaining);
        let instances = child_rows
            .filter(|_| self.exact_population(&input, normalizer, tables))
            .map(|rows| frames.saturating_mul(rows));
        Limit::Capped {
            omitted_frames,
            instances,
        }
    }

    /// Prove that every counted frame registers and preserve the remaining operand budget.
    fn exact_population(
        &mut self,
        input: &Input<'_>,
        normalizer: &mut Normalizer<'_>,
        tables: &mut table_frames::TableWork,
    ) -> bool {
        let complete = input.enclosing_rows.is_some()
            && matches!(input.population, normal::Population::Known(_))
            && normalizer.registration_is_unconditional(input.site)
            && normalizer.registration_operands_complete(
                input.site,
                &mut self.operand_proof,
                &mut self.completed_registrations,
            );
        tables.operand_work_left = if self.operand_proof.limited() {
            0
        } else {
            self.operand_proof.remaining()
        };
        complete
    }
}
