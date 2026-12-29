//! File-level reporting from completed cases and recorded sites.

mod hooks;
use super::site_kind;
use super::{
    case_reader, frame_admission, inventory, lang, normal, unkeyed_case, Dialect, Exclusion, Lines,
    Normalizer, Reach, Registers, SiteKind, SiteRecord, TestCase,
};
pub(super) use hooks::Diagnostics;
use std::path::PathBuf;

/// Convert a declaration byte range to the report's one-based UTF-16 coordinates.
pub(super) fn at_span(lines: &Lines, source: &str, start: u32, end: u32) -> super::Span {
    let (line, column) = lines.position(source, start);
    let (end_line, end_column) = lines.position(source, end);
    super::Span {
        start: super::Position { line, column },
        end: super::Position {
            line: end_line,
            column: end_column,
        },
        start_byte: start,
        end_byte: end,
    }
}

/// Represent unexpanded registrations and unsupported benchmarks without guessing their case counts.
fn append_placeholders(
    reader: &case_reader::Reader<'_, '_>,
    populations: &frame_admission::Populations,
    normalizer: &mut Normalizer<'_>,
    cases: &mut case_reader::Cases,
) {
    let found = &reader.file.found;
    let admitted = &reader.file.admitted;
    let expanded = &reader.file.expanded;
    let case_reader::Cases {
        tests, benchmarks, ..
    } = cases;
    let benchmarks = *benchmarks;
    // What a wrapper call, a module load or an escaped registration function registers is spelled
    // in another module: one excluded case per site, since how many tests it is is not known.
    let wrappers: Vec<_> = found
        .sites
        .iter()
        .filter(|site| {
            site.kind == SiteKind::Wrapper(Reach::Tasks)
                && !admitted.contains(&site.node)
                && !expanded.templates.contains(&site.node)
                && populations.registration(&reader.file.structure, normalizer, site.node)
                    != normal::Population::Known(0)
        })
        .map(|site| site.position)
        .collect();
    let elsewhere = wrappers
        .into_iter()
        .chain(found.loads.iter().copied())
        .chain(found.escapes.iter().map(|escape| escape.offset));
    for start in elsewhere {
        tests.push(unkeyed_case(
            super::at_span(reader.lines, reader.module.source, start, start),
            None,
            Some(Exclusion::RegisteredElsewhere),
        ));
    }
    // A benchmark the file is not known to run is counted, one excluded case each.
    for site in found
        .sites
        .iter()
        .filter(|site| !benchmarks && site.kind == SiteKind::Registers(Registers::Bench))
    {
        if populations.registration(&reader.file.structure, normalizer, site.node)
            == normal::Population::Known(0)
        {
            continue;
        }
        tests.push(reader.unkeyed(site, Some(Exclusion::Benchmark)));
    }
}

/// Record both load and registration locations from the file's inventory.
fn sites(
    found: &inventory::Inventory,
    lines: &Lines,
    source: &str,
    dialect: &Dialect,
) -> Vec<SiteRecord> {
    let mut sites: Vec<SiteRecord> = found
        .loads
        .iter()
        .map(|&start| {
            let (line, column) = lines.position(source, start);
            SiteRecord {
                kind: "module-load",
                line,
                line_from: line,
                column,
                chain: String::new(),
            }
        })
        .collect();
    sites.extend(found.sites.iter().map(|site| {
        let (line, column) = lines.position(source, site.position);
        SiteRecord {
            kind: site_kind(dialect, site.kind),
            line,
            line_from: lines.line(site.from),
            column,
            chain: site.chain.join("."),
        }
    }));
    sites
}

/// Count suite containers and record proved empty tables separately.
fn containers(
    reader: &case_reader::Reader<'_, '_>,
    populations: &frame_admission::Populations,
    normalizer: &mut Normalizer<'_>,
    empty_tables: &mut usize,
) -> usize {
    let tree = &reader.module.parsed.tree;
    // A suite table whose rows normalization proved empty registers nothing, like a test table;
    // every other suite declaration is a container.
    let mut containers = 0;
    for site in reader.file.suite_sites() {
        if populations.registration(&reader.file.structure, normalizer, site.node)
            == normal::Population::Known(0)
        {
            continue;
        }
        let empty = tree
            .child(site.node, "callee")
            .and_then(|callee| {
                normalizer
                    .modifiers_without_row_values(callee, site.member)
                    .rows
            })
            .is_some_and(|rows| rows.is_empty());
        if empty {
            *empty_tables += 1;
        } else {
            containers += 1;
        }
    }
    containers
}

/// Gather prerequisite refusals, consuming file-wide read status only for ordinary module reads.
fn context_refusals(
    found: &inventory::Inventory,
    ordinary: bool,
    manifest_refused: bool,
    suite_rows_refused: bool,
) -> Vec<Exclusion> {
    [
        suite_rows_refused.then_some(Exclusion::TableCaseLimit),
        found
            .import_limit
            .is_some()
            .then_some(Exclusion::ImportLimit),
        found.direct_eval.then_some(Exclusion::DynamicBindings),
        // Taken once per file, after every module its reading followed.
        (ordinary && inventory::take_unread_imports()).then_some(Exclusion::UnreadableImport),
        (ordinary && found.multiple_conditional_loads).then_some(
            if found.conditional_provider_limit {
                Exclusion::ConditionalProviderLimit
            } else {
                Exclusion::MultipleConditionalLoads
            },
        ),
        // A refused manifest leaves the read partial, whether the inventory or a later
        // resolution needed it, and whether or not the file has a test to leave out.
        (ordinary && (lang::take_manifest_refusal() || manifest_refused))
            .then_some(Exclusion::UnreadableManifest),
        found.non_hoisted_mock.then_some(Exclusion::NonHoistedMock),
        found
            .unreadable_mock_factory
            .then_some(Exclusion::UnreadableMockFactory),
        found
            .unreadable_fixture
            .then_some(Exclusion::UnreadableFixture),
    ]
    .into_iter()
    .flatten()
    .collect()
}

pub(super) struct SuiteWork<'a, 'model> {
    pub populations: &'a frame_admission::Populations,
    pub normal_setting: normal::Setting<'model>,
    pub tables: &'a mut super::table_frames::TableWork,
}

pub(super) struct Direct {
    cases: case_reader::Cases,
    sites: Vec<SiteRecord>,
    suites: Vec<TestCase>,
    containers: usize,
    suite_rows_refused: bool,
}

/// Turn direct case records into the site diagnostics and suite records for this file.
pub(super) fn direct(
    reader: &case_reader::Reader<'_, '_>,
    normalizer: &mut Normalizer<'_>,
    mut cases: case_reader::Cases,
    work: SuiteWork<'_, '_>,
) -> Direct {
    let SuiteWork {
        populations,
        normal_setting,
        tables,
    } = work;
    let super::runners::Module { source, parsed, .. } = reader.module;
    let file = reader.file;
    let setting = reader.setting;
    append_placeholders(reader, populations, normalizer, &mut cases);
    let sites = sites(&file.found, reader.lines, source, setting.dialect);
    let containers = containers(reader, populations, normalizer, &mut cases.empty_tables);
    let mut suites = super::suites::collect(
        parsed,
        &file.found,
        &file.structure,
        &reader.setup.suites,
        &cases.tests,
        normalizer,
        (setting, source),
    );
    let (rows, suite_rows_refused) = suite_rows(reader, &cases.tests, normal_setting, tables);
    suites.extend(rows);
    Direct {
        cases,
        sites,
        suites,
        containers,
        suite_rows_refused,
    }
}

/// Add suite-row comparisons when requested, sharing the file's table allowance.
fn suite_rows(
    reader: &case_reader::Reader<'_, '_>,
    tests: &[TestCase],
    normal_setting: normal::Setting<'_>,
    tables: &mut super::table_frames::TableWork,
) -> (Vec<TestCase>, bool) {
    let super::runners::Module {
        path,
        source,
        parsed,
    } = reader.module;
    let setting = reader.setting;
    let file = reader.file;
    if setting.compare_suite_rows {
        super::suites::table_rows(
            path,
            parsed,
            &file.found,
            &file.structure,
            tests,
            (normal_setting, source),
            tables,
        )
    } else {
        (Vec::new(), false)
    }
}

pub(super) struct FileInput<'a, 'model> {
    pub module: super::runners::Module<'model>,
    pub setting: super::Setting<'a>,
    pub lines: &'a Lines,
    pub file: &'a super::file_facts::Prepared,
    pub titles: &'a case_reader::SuiteNames,
    pub ordinary: bool,
    pub expansions: Vec<super::runners::Expansion>,
}

/// Merge direct and imported records before collecting hooks and final file refusals.
pub(super) fn assemble<'model>(
    input: FileInput<'_, 'model>,
    mut direct: Direct,
    normalizer: &mut Normalizer<'model>,
    diagnostics: Diagnostics<'_>,
) -> super::FileCorpus {
    let imported = super::imported::collect(
        input.expansions,
        &super::imported::Caller {
            structure: &input.file.structure,
            names: &input.titles.names,
            displays: &input.titles.displays,
            tree: &input.module.parsed.tree,
            caller_context: input.file.expanded.caller_context.as_ref(),
        },
        normalizer,
        &mut direct.cases.tests,
    );
    let hook_input = hooks::HookInput {
        module: input.module,
        setting: input.setting,
        lines: input.lines,
        file: input.file,
        tests: &direct.cases.tests,
    };
    let file_hooks = hooks::hooks(hook_input, imported, normalizer, diagnostics);
    let context_refusals = context_refusals(
        &input.file.found,
        input.ordinary,
        input.file.manifest_refused,
        direct.suite_rows_refused,
    );
    super::FileCorpus {
        diagnostic_hooks: file_hooks.diagnostic_hooks,
        import_limit: input.file.found.import_limit.clone(),
        context_refusals,
        helper_sources: file_hooks.helper_sources,
        hooks: file_hooks.hooks,
        suites: direct.suites,
        tests: direct.cases.tests,
        sites: direct.sites,
        empty_tables: direct.cases.empty_tables,
        containers: direct.containers,
        parse_errors: input.module.parsed.parse_errors,
    }
}
