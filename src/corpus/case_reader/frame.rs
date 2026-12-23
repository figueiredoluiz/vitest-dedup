//! Observe one suite frame, reserve its cases, then read the admitted row bodies.

use super::*;

mod observe;
use observe::{Authored, Observed};

pub(super) struct Frame<'a, 'model> {
    pub(super) site: &'a SiteFrames<'a, 'model>,
    pub(super) suite: &'a table_frames::Frame,
    pub(super) ordinal: usize,
    pub(super) frames_remaining: usize,
}

impl<'model> Frame<'_, 'model> {
    /// Whether concrete table-row inputs are available to seed local normalization.
    pub(super) fn materialized(&self) -> bool {
        self.suite.table && !self.suite.rows.is_empty()
    }

    /// Follow proved suite scopes to their comparison or display titles.
    fn prefix(&self, normalizer: &Normalizer<'_>, titles: &Titles) -> Option<Vec<String>> {
        normalizer
            .suites_around(self.site.site.node)?
            .iter()
            .map(|scope| {
                let call = self.site.reader.file.structure.suites.get(scope)?;
                titles.get(call)?.clone()
            })
            .collect()
    }

    /// Identify a table registration through the active dialect.
    fn is_table(&self) -> bool {
        frame_admission::is_table(self.site.reader.setting.dialect, self.site.site)
    }

    /// Read benchmark status from the registration inventory.
    fn benchmark(&self) -> bool {
        self.site.site.kind == SiteKind::Registers(Registers::Bench)
    }

    /// Observe and finish one frame, reporting whether a cap covers the remaining frames.
    pub(super) fn read(
        &self,
        normalizers: Normalizers<'_, 'model>,
        suite: SuiteView<'_>,
        output: &mut Output<'_>,
    ) -> bool {
        let Some(observed) = self.observe(normalizers.local, suite.displays, output) else {
            return false;
        };
        let capped = observed.capped;
        self.finish(normalizers, Finish { observed, suite }, output);
        capped
    }

    /// Apply population and prerequisite refusals before evaluating the callback.
    fn refusal(
        &self,
        normalizer: &Normalizer<'_>,
        observed: &Observed,
        tables: &table_frames::TableWork,
    ) -> Option<Exclusion> {
        let SiteFrames {
            reader,
            site,
            frames,
            ..
        } = self.site;
        case_admission::Assessment {
            population: observed.population,
            suite_frame: self.suite,
            enclosing_rows: frames.enclosing_rows,
            omitted_frames: observed.omitted_frames,
            site_capped: observed.capped,
            runtime_row: observed.authored.record.runtime_row,
            frames_per_declaration: tables.frames_per_declaration,
            found: &reader.file.found,
            manifest_refused: reader.file.manifest_refused,
            refused_scopes: &reader.file.expanded.refused,
        }
        .refusal(normalizer, site.node)
    }

    /// Emit refusal records or capped markers before attempting row normalization.
    fn finish(
        &self,
        normalizers: Normalizers<'_, 'model>,
        finish: Finish<'_>,
        output: &mut Output<'_>,
    ) {
        let observed = &finish.observed;
        let Authored {
            record,
            display_prefix,
        } = &observed.authored;
        let name_prefix = self.prefix(normalizers.local, finish.suite.names);
        let names = case_names::Names {
            comparison_prefix: name_prefix.as_deref(),
            display_prefix: display_prefix.as_deref(),
            pattern: record.title.as_deref(),
            rows: &observed.row_titles,
            table: self.is_table(),
        };
        let refused = case_names::Refused {
            record,
            table_rows: observed.inputs.rows().filter(|_| !observed.capped),
            names: &names,
            capped: observed.capped,
        };
        match self.admit(normalizers.local, &finish, output.work.tables) {
            Err(reason) => output.tests.extend(refused.records(reason)),
            Ok(_) if observed.capped => output.tests.push(finish.observed.authored.record),
            Ok(ready) => {
                if let Err(reason) = self.render(
                    normalizers,
                    Render {
                        names: &names,
                        observed,
                        ready,
                    },
                    output,
                ) {
                    output.tests.extend(refused.records(reason));
                }
            }
        }
    }

    /// Require both the callback and its inherited execution options to be readable.
    fn admit<'a>(
        &self,
        normalizer: &mut Normalizer<'_>,
        finish: &'a Finish<'_>,
        tables: &table_frames::TableWork,
    ) -> Result<Admitted<'a>, Exclusion> {
        let observed = &finish.observed;
        if let Some(reason) = self.refusal(normalizer, observed, tables) {
            return Err(reason);
        }
        let SiteFrames { reader, site, .. } = self.site;
        let inputs = &observed.inputs;
        let callback = case_admission::CallbackInput {
            parsed: reader.module.parsed,
            site: site.node,
            arguments: &inputs.arguments,
            modifiers: inputs.modifiers.as_ref(),
            title_known: observed.authored.record.title.is_some(),
            site_capped: observed.capped,
            benchmark: self.benchmark(),
        }
        .admit(normalizer)?;
        let context = case_options::read(
            case_options::Input {
                module: reader.module,
                structure: &reader.file.structure,
                members: &reader.file.members,
                contexts: finish.suite.contexts,
                suite_frame: self.suite,
                suites: &callback.suites,
                arguments: &inputs.arguments,
                body: callback.body,
                modifiers: callback.modifiers,
            },
            normalizer,
        )
        .ok_or(Exclusion::UnprovedRepeatCount)?;
        Ok(Admitted { callback, context })
    }

    /// Bind admitted row inputs and derive comparison records with the trace budget.
    fn render(
        &self,
        normalizers: Normalizers<'_, 'model>,
        render: Render<'_>,
        output: &mut Output<'_>,
    ) -> Result<(), Exclusion> {
        let Render {
            names,
            observed,
            ready,
        } = render;
        let Admitted { callback, context } = ready;
        let reader = self.site.reader;
        let parsed = reader.module.parsed;
        let parameters = case_admission::parameters(parsed, callback.function, callback.modifiers);
        case_rows::Reader {
            parsed,
            body: callback.body,
            function: callback.function,
            structure: &reader.file.structure,
            suite_provenance: &reader.suites.provenance,
            suites: &callback.suites,
            modifiers: callback.modifiers,
            parameters: parameters.as_deref(),
            names,
            record: &observed.authored.record,
            dialect: reader.setting.dialect,
            context,
            module_context: &reader.setup.module,
            may_skip: observed.inputs.may_skip,
            module_normalizer: normalizers.module,
        }
        .render(
            normalizers.local,
            output.work.trace.reborrow(),
            &mut output.tests,
        )
    }
}

struct Finish<'a> {
    observed: Observed,
    suite: SuiteView<'a>,
}

struct Admitted<'a> {
    callback: case_admission::Ready<'a>,
    context: case_options::Proof,
}

struct Render<'a> {
    names: &'a case_names::Names<'a>,
    observed: &'a Observed,
    ready: Admitted<'a>,
}
