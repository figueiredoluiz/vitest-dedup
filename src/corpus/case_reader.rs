//! Read recorded test sites in suite invocation order.

mod frame;
use frame::Frame;

use super::{
    case_admission, case_limit, case_names, case_options, case_rows, context, file_facts,
    frame_admission, normal, runners, table_frames, Dialect, Exclusion, NodeId, Normalizer,
    Registers, Setting, Site, SiteKind, TestCase, MAX_TABLE_CASES_PER_FILE,
};
use crate::lang::{Lines, Parsed};
use std::collections::HashMap;

pub(super) struct Reader<'a, 'model> {
    pub module: runners::Module<'model>,
    pub setting: Setting<'a>,
    pub file: &'a file_facts::Prepared,
    pub setup: &'a context::SetupContexts,
    pub suites: &'a SuiteNames,
    pub invocation: Option<&'a runners::Frame>,
    pub lines: &'a Lines,
}

pub(super) struct SuiteNames {
    pub names: Titles,
    pub displays: Titles,
    provenance: HashMap<NodeId, crate::inventory::Provenance>,
}

type Titles = HashMap<NodeId, Option<String>>;
type Contexts = HashMap<Option<NodeId>, String>;

impl SuiteNames {
    /// Keep comparison names and authored displays separately until row frames supply table titles.
    pub(super) fn read(
        file: &file_facts::Prepared,
        parsed: &Parsed,
        dialect: &Dialect,
        frame: Option<&runners::Frame>,
    ) -> Self {
        let mut suites = Self {
            names: HashMap::new(),
            displays: HashMap::new(),
            provenance: HashMap::new(),
        };
        for site in file.suite_sites() {
            let name = if frame_admission::is_table(dialect, site) {
                None
            } else {
                runners::title(parsed, site.node, frame)
            };
            suites.names.insert(site.node, name);
            suites.displays.insert(site.node, site.title.clone());
            suites.provenance.insert(site.node, site.provenance);
        }
        suites
    }
}

pub(super) struct Work<'a> {
    pub tables: &'a mut table_frames::TableWork,
    pub exports: &'a normal::Exports,
    pub trace: case_rows::TraceWork<'a>,
}

struct Output<'a> {
    work: Work<'a>,
    allowance: case_limit::Allowance<'a>,
    tests: Vec<TestCase>,
    empty_tables: usize,
}

impl<'a> Output<'a> {
    /// Start direct collection with the remaining file-wide operand work.
    fn new(parsed: &'a Parsed, work: Work<'a>) -> Self {
        let allowance = case_limit::Allowance::new(parsed, work.tables.operand_work_left);
        Self {
            work,
            allowance,
            tests: Vec::new(),
            empty_tables: 0,
        }
    }
}

pub(super) struct Cases {
    pub tests: Vec<TestCase>,
    pub empty_tables: usize,
    pub benchmarks: bool,
}

impl<'model> Reader<'_, 'model> {
    /// Preserve the authored span and readable title of a site without comparison keys.
    pub(super) fn unkeyed(&self, site: &Site, exclusion: Option<Exclusion>) -> TestCase {
        super::unkeyed_case(
            super::at_span(
                self.lines,
                self.module.source,
                site.span.start,
                site.span.end,
            ),
            runners::title(self.module.parsed, site.node, self.invocation),
            exclusion,
        )
    }

    /// Read direct registrations in inventory order and return the suite population proofs.
    pub(super) fn collect(
        &self,
        normalizer: &mut Normalizer<'model>,
        make_normalizer: impl Fn() -> Normalizer<'model>,
        work: Work<'_>,
    ) -> (Cases, frame_admission::Populations) {
        let populations = frame_admission::Populations::read(
            &self.module.parsed.tree,
            &self.file.found,
            self.setting.dialect,
            normalizer,
        );
        let mut output = Output::new(self.module.parsed, work);
        let benchmarks = self.file.benchmarks(self.setting);
        let admission = frame_admission::Input {
            module: self.module,
            found: &self.file.found,
            structure: &self.file.structure,
            populations: &populations,
            invocation: self.invocation,
            setting: self.setting,
        };
        let deferral = normal::titles::Deferral {
            suites: &self.file.structure.suites,
            returning: &self.file.returning,
        };
        for site in self.file.direct_test_sites(benchmarks) {
            let registration = SiteRegistration {
                reader: self,
                site,
                deferral: &deferral,
            };
            registration.collect(
                FramePlan {
                    admission: &admission,
                    make_normalizer: &make_normalizer,
                },
                normalizer,
                &mut output,
            );
        }
        (
            Cases {
                tests: output.tests,
                empty_tables: output.empty_tables,
                benchmarks,
            },
            populations,
        )
    }
}

struct SiteFrames<'a, 'model> {
    reader: &'a Reader<'a, 'model>,
    site: &'a Site,
    deferral: &'a normal::titles::Deferral<'a>,
    frames: &'a frame_admission::Frames<'a>,
}

struct SiteRegistration<'a, 'model> {
    reader: &'a Reader<'a, 'model>,
    site: &'a Site,
    deferral: &'a normal::titles::Deferral<'a>,
}

struct FramePlan<'a, F> {
    admission: &'a frame_admission::Input<'a>,
    make_normalizer: &'a F,
}

impl<'model> SiteRegistration<'_, 'model> {
    /// Count proved empty tables without constructing case records for them.
    fn collect(
        &self,
        plan: FramePlan<'_, impl Fn() -> Normalizer<'model>>,
        normalizer: &mut Normalizer<'model>,
        output: &mut Output<'_>,
    ) {
        let plan_result = plan.admission.plan(
            self.site,
            normalizer,
            frame_admission::Runtime {
                exports: output.work.exports,
                tables: output.work.tables,
            },
        );
        match plan_result {
            frame_admission::Plan::Frames(frames) => {
                let cases = SiteFrames {
                    reader: self.reader,
                    site: self.site,
                    deferral: self.deferral,
                    frames: &frames,
                };
                cases.read(normalizer, plan.make_normalizer, output);
            }
            frame_admission::Plan::EmptyTable => output.empty_tables += 1,
            frame_admission::Plan::Unregistered => {}
        }
    }
}

impl<'model> SiteFrames<'_, 'model> {
    /// Walk suite frames in order, stopping once a marker represents the capped remainder.
    fn read(
        &self,
        normalizer: &mut Normalizer<'model>,
        make_normalizer: &impl Fn() -> Normalizer<'model>,
        output: &mut Output<'_>,
    ) {
        let frame_count = self.frames.suite_frames.len();
        for (ordinal, suite) in self.frames.suite_frames.iter().enumerate() {
            let frame = Frame {
                site: self,
                suite,
                ordinal,
                frames_remaining: frame_count - ordinal,
            };
            let capped = if frame.materialized() {
                self.read_materialized(
                    &frame,
                    Normalizers {
                        local: &mut make_normalizer().for_suite_values(suite.values.clone()),
                        module: Some(normalizer),
                    },
                    output,
                )
            } else {
                frame.read(
                    Normalizers {
                        local: normalizer,
                        module: None,
                    },
                    SuiteView {
                        contexts: &self.reader.setup.suites,
                        names: &self.reader.suites.names,
                        displays: &self.reader.suites.displays,
                    },
                    output,
                )
            };
            if capped {
                break;
            }
        }
    }

    /// Overlay known suite-row titles and setup context for the active frame.
    fn read_materialized(
        &self,
        frame: &Frame<'_, 'model>,
        normalizers: Normalizers<'_, 'model>,
        output: &mut Output<'_>,
    ) -> bool {
        let contexts = self.reader.setup.for_suite_frame(
            &self.reader.module.parsed.tree,
            normalizers.local,
            output.work.tables,
        );
        let mut names = self.reader.suites.names.clone();
        names.extend(frame.suite.names.clone());
        let mut displays = self.reader.suites.displays.clone();
        displays.extend(frame.suite.display.clone());
        frame.read(
            normalizers,
            SuiteView {
                contexts: &contexts,
                names: &names,
                displays: &displays,
            },
            output,
        )
    }
}

struct SuiteView<'a> {
    contexts: &'a Contexts,
    names: &'a Titles,
    displays: &'a Titles,
}

struct Normalizers<'a, 'model> {
    local: &'a mut Normalizer<'model>,
    module: Option<&'a Normalizer<'model>>,
}
