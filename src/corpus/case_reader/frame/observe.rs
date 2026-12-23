//! Read authored frame data and reserve the shared case allowance.

use super::*;

pub(super) struct Authored {
    pub(super) record: TestCase,
    pub(super) display_prefix: Option<Vec<String>>,
}

struct Reservation<'a> {
    inputs: &'a Inputs,
    remaining_cases: usize,
    population: normal::Population,
}

pub(super) struct Inputs {
    pub(super) modifiers: Option<normal::Modifiers>,
    pub(super) arguments: Vec<NodeId>,
    pub(super) refused_rows: Option<usize>,
    pub(super) may_skip: bool,
}

impl Inputs {
    pub(super) fn rows(&self) -> Option<&[normal::TableRow]> {
        self.modifiers.as_ref()?.rows.as_deref()
    }
}

pub(super) struct Observed {
    pub(super) authored: Authored,
    pub(super) inputs: Inputs,
    pub(super) population: normal::Population,
    pub(super) row_titles: HashMap<usize, case_names::Variants>,
    pub(super) omitted_frames: Option<usize>,
    pub(super) capped: bool,
}

impl Frame<'_, '_> {
    pub(super) fn observe(
        &self,
        normalizer: &mut Normalizer<'_>,
        displays: &Titles,
        output: &mut Output<'_>,
    ) -> Option<Observed> {
        let population = if self.materialized() {
            normalizer.population(self.site.site.node)
        } else {
            self.site.frames.base_population
        };
        if population == normal::Population::Known(0) {
            return None;
        }
        let mut authored = self.authored(normalizer, displays, population);
        let remaining_cases = if self.suite.over_limit {
            0
        } else {
            MAX_TABLE_CASES_PER_FILE - output.work.tables.cases_used
        };
        let inputs = self.inputs(normalizer, remaining_cases, &mut authored.record);
        let limit = self.reserve(
            normalizer,
            output,
            Reservation {
                inputs: &inputs,
                remaining_cases,
                population,
            },
        );
        let capped = limit.capped();
        let omitted_frames = limit.omitted_frames();
        limit.apply(&mut authored.record);
        let visible_modifiers = inputs.modifiers.as_ref().filter(|_| !capped);
        let row_titles = self.row_titles(normalizer, &mut authored.record, visible_modifiers);
        if self.suite.table && !capped {
            authored.record.runtime_row = self.runtime_row(inputs.rows());
        }
        output.empty_tables += usize::from(!capped && inputs.rows().is_some_and(<[_]>::is_empty));
        Some(Observed {
            authored,
            inputs,
            population,
            row_titles,
            omitted_frames,
            capped,
        })
    }

    fn reserve(
        &self,
        normalizer: &mut Normalizer<'_>,
        output: &mut Output<'_>,
        reservation: Reservation<'_>,
    ) -> case_limit::Limit {
        let Reservation {
            inputs,
            remaining_cases,
            population,
        } = reservation;
        output.allowance.reserve(
            case_limit::Input {
                site: self.site.site.node,
                population,
                enclosing_rows: self.site.frames.enclosing_rows,
                suite_frame: self.suite,
                frames_remaining: self.frames_remaining,
                table_rows: inputs.rows(),
                refused_rows: inputs.refused_rows,
                is_table: self.is_table(),
                remaining_cases,
            },
            normalizer,
            output.work.tables,
        )
    }

    /// Display identity survives refusal. Comparison names consume the separately proved values.
    fn authored(
        &self,
        normalizer: &Normalizer<'_>,
        displays: &Titles,
        population: normal::Population,
    ) -> Authored {
        let SiteFrames {
            reader,
            site,
            deferral,
            ..
        } = self.site;
        let mut record = reader.unkeyed(site, None);
        record.title = runners::title_in_suite(
            reader.module.parsed,
            site.node,
            runners::SuiteTitle {
                frame: reader.invocation,
                bindings: &self.suite.values,
                deferral,
            },
        );
        if let normal::Population::Known(iterations) = population {
            record.iterations = iterations;
        }
        record.benchmark = self.benchmark();
        record.suite_rows = self.suite.rows.clone();
        let display_prefix = self.prefix(normalizer, displays);
        record.full_title = record
            .title
            .as_deref()
            .and_then(|title| case_names::with_display_prefix(display_prefix.as_deref(), title));
        Authored {
            record,
            display_prefix,
        }
    }

    fn inputs(
        &self,
        normalizer: &mut Normalizer<'_>,
        remaining_cases: usize,
        record: &mut TestCase,
    ) -> Inputs {
        let SiteFrames {
            reader,
            site,
            frames,
            ..
        } = self.site;
        let tree = &reader.module.parsed.tree;
        let (modifiers, refused_rows) = if let Some(modifiers) = frames.derived {
            (Some(modifiers.clone()), None)
        } else if let Some(callee) = frames.callee {
            let (modifiers, count) =
                normalizer.modifiers_with_row_limit(callee, site.member, remaining_cases);
            (Some(modifiers), count)
        } else {
            (None, None)
        };
        let arguments: Vec<_> = tree
            .list_entries(site.node, "arguments")
            .flatten()
            .collect();
        let unmodified = normal::Modifiers::default();
        let activation =
            normalizer
                .activation(modifiers.as_ref().unwrap_or(&unmodified), &arguments)
                .within(normalizer.enclosing_activation(site.node, |call| {
                    reader.file.members.get(&call).copied()
                }));
        record.inert = activation.inert;
        // A written todo without a callback stays outside the quality gate, even when capped.
        record.bodyless = modifiers.is_some()
            && normalizer.callback(site.node).is_none()
            && !arguments
                .iter()
                .any(|argument| tree.kind(*argument) == "SpreadElement");
        Inputs {
            modifiers,
            arguments,
            refused_rows,
            may_skip: activation.may_skip,
        }
    }

    fn row_titles(
        &self,
        normalizer: &mut Normalizer<'_>,
        record: &mut TestCase,
        modifiers: Option<&normal::Modifiers>,
    ) -> HashMap<usize, case_names::Variants> {
        normalizer.take_unsupported_title();
        let titles = case_names::render_rows(
            self.site.reader.module.parsed,
            normalizer,
            record,
            modifiers,
        );
        record.unsupported = self
            .suite
            .unsupported
            .or(normalizer.take_unsupported_title());
        titles
    }

    fn runtime_row(&self, rows: Option<&[normal::TableRow]>) -> Option<usize> {
        let stride = rows
            .and_then(|rows| rows.iter().map(|row| row.index).max())
            .and_then(|index| index.checked_add(1))
            .unwrap_or(1);
        self.ordinal.checked_mul(stride)
    }
}
