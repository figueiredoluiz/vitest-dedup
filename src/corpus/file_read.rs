//! Orchestrate one ordinary module or an already proved registration invocation.

use super::{
    case_reader, case_rows, context, file_facts, normal, read_report, runners, FileCorpus, Lines,
    Normalizer, Refusal, Run, Setting,
};

/// Analyze the module over its own tree and cached source view.
pub(super) fn read_parsed(
    module: runners::Module<'_>,
    setting: Setting<'_>,
    run: &mut Run,
    frame: Option<runners::Frame>,
) -> Result<FileCorpus, Refusal> {
    read_with_lines(module, setting, run, frame, None)
}

/// Analyze a module using the line index of its exact source when the caller already owns it.
pub(super) fn read_with_lines(
    module: runners::Module<'_>,
    setting: Setting<'_>,
    run: &mut Run,
    frame: Option<runners::Frame>,
    lines: Option<&Lines>,
) -> Result<FileCorpus, Refusal> {
    let mut file = file_facts::read(module, setting, run, frame.as_ref());
    let owned_lines;
    let lines = match lines {
        Some(lines) => lines,
        None => {
            owned_lines = index_source(module.source);
            &owned_lines
        }
    };
    let request = Request {
        module,
        setting,
        frame: frame.as_ref(),
        lines,
    };
    let settings = request.normalization(&run.exports);
    let context = DirectWork::new(
        settings,
        &run.sources,
        CaseWork {
            diagnostics: run.diagnostics,
            tables: &mut run.tables,
            ordinary: &mut run.binding_work,
            diagnostic: &mut run.diagnostic_binding_work,
        },
        request.frame,
    );
    let make_normalizer = || request.normalizer(&file.structure, settings);
    let mut normalizer = make_normalizer();
    let (direct, titles) = request.direct(
        &mut normalizer,
        make_normalizer,
        DirectInput {
            file: &file,
            work: context,
        },
    );
    let expansions = std::mem::take(&mut file.expanded.calls);
    let input = request.report(&file, &titles, expansions);
    Ok(read_report::assemble(
        input,
        direct,
        &mut normalizer,
        read_report::Diagnostics {
            enabled: run.diagnostics,
            sources: &run.sources,
            work: &mut run.diagnostic_binding_work,
        },
    ))
}

/// Build the line-start table used by direct test and diagnostic record assembly.
pub(super) fn index_source(source: &str) -> Lines {
    #[cfg(test)]
    INDEXED_SOURCE_BYTES.set(INDEXED_SOURCE_BYTES.get() + source.len());
    Lines::new(source)
}

#[cfg(test)]
thread_local! {
    pub(super) static INDEXED_SOURCE_BYTES: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
}

struct Request<'a> {
    module: runners::Module<'a>,
    setting: Setting<'a>,
    frame: Option<&'a runners::Frame>,
    lines: &'a Lines,
}

struct CaseWork<'a> {
    diagnostics: bool,
    tables: &'a mut super::table_frames::TableWork,
    ordinary: &'a mut crate::behavior::BindingWork,
    diagnostic: &'a mut crate::behavior::BindingWork,
}

struct DirectWork<'a> {
    settings: normal::Setting<'a>,
    sources: &'a super::lang::Sources,
    cases: case_reader::Work<'a>,
}

struct DirectInput<'a> {
    file: &'a file_facts::Prepared,
    work: DirectWork<'a>,
}

impl<'a> DirectWork<'a> {
    /// Share table and trace budgets while withholding test records on hook-only passes.
    fn new(
        settings: normal::Setting<'a>,
        sources: &'a super::lang::Sources,
        work: CaseWork<'a>,
        frame: Option<&runners::Frame>,
    ) -> Self {
        let retain_tests = frame.is_none_or(|frame| !frame.diagnostic_only);
        let cases = case_reader::Work {
            exports: settings.exports,
            tables: work.tables,
            trace: case_rows::TraceWork {
                retain_tests,
                diagnostics: retain_tests && work.diagnostics,
                ordinary: work.ordinary,
                diagnostic: work.diagnostic,
            },
        };
        Self {
            settings,
            sources,
            cases,
        }
    }

    /// Reuse the direct case population proofs when assembling suites and diagnostics.
    fn collect<'model>(
        self,
        reader: &case_reader::Reader<'_, 'model>,
        normalizer: &mut Normalizer<'model>,
        make_normalizer: impl Fn() -> Normalizer<'model>,
    ) -> read_report::Direct {
        let case_reader::Work {
            exports,
            tables,
            trace,
        } = self.cases;
        let (cases, populations) = reader.collect(
            normalizer,
            make_normalizer,
            case_reader::Work {
                exports,
                tables,
                trace,
            },
        );
        read_report::direct(
            reader,
            normalizer,
            cases,
            read_report::SuiteWork {
                populations: &populations,
                normal_setting: self.settings,
                tables,
            },
        )
    }
}

impl<'request> Request<'request> {
    /// Pass the file's dialect, root, exports, and formatting to each normalizer.
    fn normalization<'model>(
        &'model self,
        exports: &'model normal::Exports,
    ) -> normal::Setting<'model> {
        normal::Setting {
            dialect: self.setting.dialect,
            root: self.setting.root,
            exports,
            formatting: self.setting.formatting,
        }
    }
    /// Bind the selected invocation's proved inputs when normalizing its registrations.
    fn normalizer<'model>(
        &'model self,
        structure: &'model super::Structure,
        settings: normal::Setting<'model>,
    ) -> Normalizer<'model> {
        let normalizer = Normalizer::new(self.module.path, self.module.parsed, settings, structure);
        match self.frame {
            Some(frame) => normalizer.for_registration(frame.function, frame.bindings.clone()),
            None => normalizer,
        }
    }

    /// Read direct cases under the setup context and suite titles for this file.
    fn direct<'model>(
        &self,
        normalizer: &mut Normalizer<'model>,
        make_normalizer: impl Fn() -> Normalizer<'model>,
        input: DirectInput<'_>,
    ) -> (read_report::Direct, case_reader::SuiteNames)
    where
        'request: 'model,
    {
        let DirectInput { file, work } = input;
        let setup = self.setup(file, work.sources, normalizer);
        let titles = case_reader::SuiteNames::read(
            file,
            self.module.parsed,
            self.setting.dialect,
            self.frame,
        );
        let reader = case_reader::Reader {
            module: self.module,
            setting: self.setting,
            file,
            setup: &setup,
            suites: &titles,
            invocation: self.frame,
            lines: self.lines,
        };
        let direct = work.collect(&reader, normalizer, make_normalizer);
        (direct, titles)
    }

    /// Read setup effects with the same source authority and admitted runner calls as the file.
    fn setup(
        &self,
        file: &file_facts::Prepared,
        sources: &super::lang::Sources,
        normalizer: &mut Normalizer<'_>,
    ) -> context::SetupContexts {
        context::collect(
            context::Input {
                tree: &self.module.parsed.tree,
                found: &file.found,
                structure: &file.structure,
                admitted: &file.admitted,
                caller_hooks_proved: file.expanded.caller_context.is_some(),
                inert_statements: self
                    .frame
                    .and_then(|frame| frame.inert_statements.as_deref())
                    .or(file.expanded.inert_statements.as_deref()),
                path: self.module.path,
                root: self.setting.root,
                sources,
            },
            normalizer,
        )
    }

    /// Carry the completed expansions and the ordinary-read flag into report assembly.
    fn report<'a>(
        &'a self,
        file: &'a file_facts::Prepared,
        titles: &'a case_reader::SuiteNames,
        expansions: Vec<runners::Expansion>,
    ) -> read_report::FileInput<'a, 'request> {
        read_report::FileInput {
            module: self.module,
            setting: self.setting,
            lines: self.lines,
            file,
            titles,
            ordinary: self.frame.is_none(),
            expansions,
        }
    }
}
