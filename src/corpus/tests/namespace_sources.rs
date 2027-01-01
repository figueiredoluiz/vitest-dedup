//! Corpus regression controls.
use super::*;

mod config_reads;

/// The project's configuration is read only where its answer can stand in one. A file whose
/// helpers all stand behind recorded loads withholds nothing, a file that proves no dependency
/// records and reports nothing, and a single provider with no import to select records none, so
/// none of them reads it; none is read until every ancestor has proved free of a workspace file
/// and every governing configuration has proved inside the analysis root and a regular file; and a
/// configuration the framework passes over is never read. In a committed view a read that fails
/// refuses the baseline, so a configuration the view cannot decode refuses none for them and
/// changes no answer. A load that does depend on the configuration still reads it.
#[test]
fn recorded_conditional_loads_read_no_project_configuration() {
    let helper = include_str!("../../../fixtures/oracle/conditional-namespace-load/helper.ts");
    let helper2 = helper.replace("selected helper case", "selected helper2 case");
    let barrel = include_str!("../../../fixtures/oracle/conditional-namespace-load/barrel.ts");

    // A configuration the committed view cannot decode: the working tree reads none of it and
    // withholds the load, and a committed view refuses the baseline for reading it.
    let undecodable: &[u8] = b"export default { test: {} } // \xff\n";
    let mut at_limit = b"export default {}\n".to_vec();
    at_limit.resize(
        crate::framework::vitest::config::MAX_CONFIG_SOURCE_BYTES as usize,
        b' ',
    );
    let mut past_limit = at_limit.clone();
    past_limit.push(0xff);
    // The analysis root inside the repository, the test file, its statements, what else the
    // project holds, the loads the working tree records, and whether the committed view stays
    // readable. The mocking namespace is imported only by the file that calls it: an import of it
    // that is never called keeps a file off the namespace route.
    for case in config_reads::cases(config_reads::Inputs {
        helper,
        helper2: &helper2,
        barrel,
        undecodable,
        at_limit: &at_limit,
        past_limit: &past_limit,
    }) {
        assert_configuration_reads(case);
    }
}

/// A file can opt into an environment that fails before evaluation, even without a config.
#[test]
fn single_conditional_namespace_load_refuses_environment_directives() {
    let root =
        include_str!("../../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let barrel = include_str!("../../../fixtures/oracle/conditional-namespace-load/barrel.ts");
    let helper = include_str!("../../../fixtures/oracle/conditional-namespace-load/helper.ts");
    let directive = include_str!(
        "../../../tests/fixtures/conditional-namespace-load/environment-directive.txt"
    );
    let jest = directive.replace("@vitest-environment", "@jest-environment");
    for (directive, loads) in [("", 1), (directive, 0), (jest.as_str(), 0)] {
        let root = format!("{directive}{root}");
        assert_owned_conditional_namespace_route(
            &[
                ("conditional.test.ts", root.as_str()),
                ("barrel.ts", barrel),
                ("helper.ts", helper),
            ],
            loads,
        );
    }
}

/// An explicit file can resolve without Vitest being able to erase its TypeScript syntax.
#[test]
fn single_conditional_namespace_load_refuses_untransformed_cts() {
    let root =
        include_str!("../../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let barrel = include_str!("../../../fixtures/oracle/conditional-namespace-load/barrel.ts");
    let helper =
        include_str!("../../../tests/fixtures/conditional-namespace-load/typed-condition.ts");
    for (file, loads) in [("helper.cts", 0), ("helper.ts", 1)] {
        let barrel = barrel.replace("'./helper'", &format!("'./{file}'"));
        assert_owned_conditional_namespace_route(
            &[
                ("conditional.test.ts", root),
                ("barrel.ts", &barrel),
                (file, helper),
            ],
            loads,
        );
    }
}

/// CommonJS suffixes leave both edges unknown even when the source path is explicit.
#[test]
fn single_conditional_namespace_load_refuses_unresolved_vite_suffixes() {
    let root =
        include_str!("../../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let barrel = include_str!("../../../fixtures/oracle/conditional-namespace-load/barrel.ts");
    let helper = include_str!("../../../fixtures/oracle/conditional-namespace-load/helper.ts");
    for suffix in ["cts", "cjs"] {
        for (barrel_path, helper_path) in [
            (format!("barrel.{suffix}"), String::from("helper.ts")),
            (String::from("barrel.ts"), format!("helper.{suffix}")),
        ] {
            let explicit_root = root.replace("'./barrel'", &format!("'./{barrel_path}'"));
            let explicit_barrel = barrel.replace("'./helper'", &format!("'./{helper_path}'"));
            for (root, barrel) in [
                (root, barrel),
                (explicit_root.as_str(), explicit_barrel.as_str()),
            ] {
                assert_owned_conditional_namespace_route(
                    &[
                        ("conditional.test.ts", root),
                        (&barrel_path, barrel),
                        (&helper_path, helper),
                    ],
                    0,
                );
            }
        }
    }
}

/// Either ambiguous edge withholds the load, while explicit TypeScript paths still record it.
#[test]
fn single_conditional_namespace_load_refuses_competing_sources() {
    let root =
        include_str!("../../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let barrel = include_str!("../../../fixtures/oracle/conditional-namespace-load/barrel.ts");
    let helper = include_str!("../../../fixtures/oracle/conditional-namespace-load/helper.ts");
    let inactive =
        include_str!("../../../tests/fixtures/conditional-namespace-load/no-registration.js");
    let explicit_root = root.replace("'./barrel'", "'./barrel.ts'");
    let explicit_barrel = barrel.replace("'./helper'", "'./helper.ts'");
    for other in ["barrel.js", "helper.js"] {
        for (root, barrel, loads) in [
            (root, barrel, 0),
            (explicit_root.as_str(), explicit_barrel.as_str(), 1),
        ] {
            assert_owned_conditional_namespace_route(
                &[
                    ("conditional.test.ts", root),
                    ("barrel.ts", barrel),
                    ("helper.ts", helper),
                    (other, inactive),
                ],
                loads,
            );
        }
    }
}

/// Provider tracking overflow reports its own cause even when each direct import records a load.
#[test]
fn conditional_provider_limit_reports_its_actual_cause() {
    let helper = include_str!("../../../fixtures/oracle/conditional-namespace-load/helper.ts");
    let mut sources = Vec::new();
    let imports: Vec<_> = (0..=256)
        .map(|index| {
            sources.push((format!("helper{index}.ts"), helper.to_owned()));
            format!("import './helper{index}';")
        })
        .collect();
    // Read small groups first so the root reuses the provider summaries within its import budget.
    let mut roots = Vec::new();
    for (index, group) in imports.chunks(32).enumerate() {
        let path = format!("warm{index}.test.ts");
        sources.push((path.clone(), conditional_root(&group.join("\n"))));
        roots.push(path);
    }
    for (path, count) in [("at.test.ts", 256), ("past.test.ts", 257)] {
        sources.push((
            path.to_owned(),
            conditional_root(&imports[..count].join("\n")),
        ));
        roots.push(path.to_owned());
    }
    let files: Vec<_> = sources
        .iter()
        .map(|(path, source)| (path.as_str(), source.as_str()))
        .collect();
    let roots: Vec<_> = roots.iter().map(String::as_str).collect();
    let mut corpora = corpora(&files, &roots);
    let past = corpora.pop().unwrap();
    let at = corpora.pop().unwrap();
    assert!(at.context_refusals.is_empty(), "{:?}", at.context_refusals);
    assert_conditional_namespace_corpus("at.test.ts", at, 256);
    assert_eq!(past.context_refusals.len(), 1);
    assert_eq!(
        past.context_refusals[0].reason(),
        Some((
            crate::model::ExclusionReason::HelperExportUnreadable,
            "conditional registration helper tracking exceeded its limit, so the number of registrations that could not be established is unknown",
        ))
    );
    assert_conditional_namespace_corpus("past.test.ts", past, 257);
}

/// A quoted registration export still crosses an ordinary star with either internal spelling.
#[test]
fn single_conditional_namespace_load_retains_quoted_star_bindings() {
    for name in [r"\0selected-load", r"\0selected-namespace-load"] {
        let source = format!(
            r#"import {{ "{name}" as check }} from './barrel'; check('quoted binding', () => {{}});"#
        );
        let helper = format!(r#"export {{ test as "{name}" }} from 'vitest';"#);
        let [corpus] = corpora(
            &[
                ("case.test.ts", &source),
                ("barrel.ts", "export * from './helper';"),
                ("helper.ts", &helper),
            ],
            &["case.test.ts"],
        )
        .try_into()
        .unwrap();
        assert_eq!(corpus.tests.len(), 1, "{name}");
        assert_eq!(corpus.tests[0].title.as_deref(), Some("quoted binding"));
    }
}

/// Compare working and committed authority for one configuration-read boundary.
fn assert_configuration_reads(case: config_reads::ReadCase<'_>) {
    use crate::lang::Sources;
    let (analysis_root, test, statements, others, loads, readable) = case;
    let source = test_source(statements);
    let mut files: Vec<(&str, &[u8])> = vec![(test, source.as_bytes())];
    files.extend(others);
    let dir = crate::modes::tests::repository_with(&files);
    let project = dir.path().canonicalize().unwrap();
    let root = if analysis_root.is_empty() {
        project.clone()
    } else {
        project.join(analysis_root)
    };
    let path = project.join(test);
    let relative = path.strip_prefix(&root).unwrap();
    let mut working = Engine::default();
    working.read(
        &path,
        relative,
        &source,
        Setting::vitest5(&root),
        false,
        Vec::new(),
    );
    assert_eq!(working.tests, 2 + loads, "{statements}");
    assert_eq!(working.eligible, 2, "{statements}");
    let view =
        std::sync::Arc::new(crate::modes::RevisionFiles::load(&project, "HEAD", None).unwrap());
    let mut committed = Engine::with_sources(Sources::committed(view.clone()));
    committed.read(
        &path,
        relative,
        &source,
        Setting::vitest5(&root),
        false,
        Vec::new(),
    );
    assert_eq!(committed.tests, working.tests, "{statements}");
    assert_eq!(committed.eligible, working.eligible, "{statements}");
    let read = view.ensure_readable();
    assert_eq!(read.is_ok(), readable, "{statements}: {read:?}");
    if let Err(error) = read {
        assert!(error.to_string().contains("not valid UTF-8"), "{error}");
    }
}

/// Build the same two owned tests after the requested import statements.
fn test_source(statements: &str) -> String {
    format!(
        "{statements}\n\
             test('conditional namespace left', () => expect(11).toBe(11));\n\
             test('conditional namespace right', () => expect(11).toBe(11));"
    )
}
