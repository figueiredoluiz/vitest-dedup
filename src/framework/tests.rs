use super::vitest::{self, DIALECT};
use super::{current, Chain, HookTiming, Registers, TableRows};
use std::collections::HashSet;
use std::path::Path;

/// Framework-neutral source files and directories: no string literal in their production code
/// may be a name the dialect declares. Unit tests (`tests.rs`, `tests/`) are exempt: they spell the
/// API in the sources they analyze. New neutral modules join this list as they land.
const NEUTRAL: &[&str] = &[
    "src/behavior.rs",
    "src/behavior",
    "src/framework.rs",
    "src/lang.rs",
    "src/lang",
    "src/inventory.rs",
    "src/inventory",
    "src/normal.rs",
    "src/normal",
    "src/corpus.rs",
    "src/corpus",
];

/// Literals a neutral file may spell although a dialect declares them, because they mean something
/// else there: each is JavaScript vocabulary that collides with an API name.
const COLLISIONS: &[(&str, &str)] = &[
    // TypeScript's `override` modifier on a class member, dropped from the normal form.
    ("src/normal/form.rs", "override"),
    // The `for` keyword, which the parser preflight counts as recursive syntax.
    ("src/lang/limits.rs", "for"),
    // ESTree's field for the condition of an `if`.
    ("src/inventory/module/closed_wrappers.rs", "test"),
    ("src/inventory/module/mocking.rs", "test"),
    ("src/inventory/module/receivers.rs", "test"),
    // The same field, in the trace walk's control flow.
    ("src/behavior.rs", "test"),
    ("src/behavior/dataflow.rs", "test"),
    // The same field, in a suite statement's completions.
    ("src/lang/completion.rs", "test"),
    // The same field, a counted loop's condition.
    ("src/normal/population.rs", "test"),
    // The same field, a branch a `let` title's writes are replayed under.
    ("src/normal/titles.rs", "test"),
];

/// The string literals in `source`, with `//` comments removed first so prose may name the API.
fn string_literals(source: &str) -> Vec<String> {
    let mut literals = Vec::new();
    for line in source.lines() {
        let mut chars = line.chars().peekable();
        let mut current: Option<String> = None;
        while let Some(c) = chars.next() {
            match (&mut current, c) {
                (None, '/') if chars.peek() == Some(&'/') => break,
                (None, '"') => current = Some(String::new()),
                (Some(text), '\\') => {
                    if let Some(escaped) = chars.next() {
                        text.push(escaped);
                    }
                }
                (Some(_), '"') => literals.extend(current.take()),
                (Some(text), c) => text.push(c),
                (None, _) => {}
            }
        }
    }
    literals
}

/// Every `.rs` file a `NEUTRAL` entry names, recursively for directories.
fn neutral_files(root: &Path) -> Vec<std::path::PathBuf> {
    let mut files = Vec::new();
    let mut pending: Vec<_> = NEUTRAL.iter().map(|entry| root.join(entry)).collect();
    while let Some(path) = pending.pop() {
        assert!(
            path.exists(),
            "neutral entry {} does not exist",
            path.display()
        );
        if path.is_dir() {
            for entry in std::fs::read_dir(&path).unwrap() {
                pending.push(entry.unwrap().path());
            }
        } else if path.extension().is_some_and(|extension| extension == "rs")
            && !is_unit_test(path.strip_prefix(root).unwrap_or(&path))
        {
            files.push(path);
        }
    }
    files
}

/// Whether `path`, relative to the repository, holds unit tests rather than production code.
fn is_unit_test(path: &Path) -> bool {
    path.file_name().is_some_and(|name| name == "tests.rs")
        || path
            .components()
            .any(|component| component.as_os_str() == "tests")
}

/// The names in `literals` that `names` declares.
fn violations<'a>(literals: &'a [String], names: &HashSet<&str>) -> Vec<&'a str> {
    literals
        .iter()
        .map(String::as_str)
        .filter(|literal| names.contains(literal))
        .collect()
}

#[test]
fn neutral_modules_spell_no_api_name() {
    let names: HashSet<&str> = DIALECT.names().collect();
    assert!(
        names.len() >= 30,
        "the dialect declares only {} names",
        names.len()
    );
    let files = neutral_files(Path::new(env!("CARGO_MANIFEST_DIR")));
    for (file, literal) in COLLISIONS {
        assert!(
            names.contains(literal),
            "{literal} is no longer an API name; drop its exemption"
        );
        let source =
            std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(file)).unwrap();
        assert!(
            string_literals(&source)
                .iter()
                .any(|found| found == literal),
            "{file} no longer spells {literal}; drop its exemption"
        );
    }
    assert!(
        files.len() >= NEUTRAL.len(),
        "only {} neutral files were scanned",
        files.len()
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for file in files {
        let literals = string_literals(&std::fs::read_to_string(&file).unwrap());
        let relative = file
            .strip_prefix(root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        let mut found = violations(&literals, &names);
        found.retain(|literal| !COLLISIONS.contains(&(relative.as_str(), *literal)));
        assert!(
            found.is_empty(),
            "{} spells API names {found:?}; read them from the dialect",
            file.display()
        );
    }
}

/// The behavior layer reads its assertion vocabulary from the dialect: no production file there
/// spells an entry, a qualifier or a modifier. The names are deliberately absent from `names()`
/// (`not` is common prose, and a collision exemption for it would be noise), so the boundary
/// carries its own check over the same scan.
#[test]
fn the_behavior_layer_reads_its_assertions_from_the_dialect() {
    let vocabulary: HashSet<&str> = DIALECT
        .assertions
        .iter()
        .flat_map(|entry| {
            std::iter::once(entry.name)
                .chain(std::iter::once(entry.label))
                .chain(entry.qualifiers.iter().copied())
                .chain(entry.modifiers.iter().copied())
        })
        .collect();
    assert!(
        vocabulary.len() >= 5,
        "the dialect declares only {vocabulary:?} assertion vocabulary"
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let files: Vec<_> = neutral_files(root)
        .into_iter()
        .filter(|file| file.to_string_lossy().contains("src/behavior"))
        .collect();
    assert!(
        files.len() >= 2,
        "only {} behavior files were scanned",
        files.len()
    );
    for file in files {
        let literals = string_literals(&std::fs::read_to_string(&file).unwrap());
        let found = violations(&literals, &vocabulary);
        assert!(
            found.is_empty(),
            "{} spells assertion vocabulary {found:?}; read it from the dialect",
            file.display()
        );
    }
}

/// The vocabulary check rejects a planted API name and keeps ordinary escaped prose.
#[test]
fn the_boundary_check_rejects_a_planted_api_name() {
    let names: HashSet<&str> = DIALECT.names().collect();
    let planted = string_literals("let kind = \"beforeEach\"; // \"skip\" in a comment is prose");
    assert_eq!(violations(&planted, &names), ["beforeEach"]);
    let escaped = string_literals(r#"let text = "say \"hi\""; let other = "describe";"#);
    assert_eq!(escaped, ["say \"hi\"", "describe"]);
    assert_eq!(violations(&escaped, &names), ["describe"]);
    assert!(is_unit_test(Path::new("src/lang/tests.rs")));
    assert!(is_unit_test(Path::new(
        "src/framework/vitest/projects/tests/glob_budget.rs"
    )));
    assert!(!is_unit_test(Path::new("src/lang/tree.rs")));
}

/// Where the repository is checked out does not decide which of its files are unit tests.
#[test]
fn a_checkout_under_a_tests_directory_keeps_its_neutral_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("tests").join("checkout");
    for entry in NEUTRAL {
        let path = root.join(entry);
        if entry.ends_with(".rs") {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
        } else {
            std::fs::create_dir_all(&path).unwrap();
            std::fs::write(path.join("code.rs"), "").unwrap();
            std::fs::write(path.join("tests.rs"), "").unwrap();
        }
    }
    let files = neutral_files(&root);
    assert_eq!(files.len(), NEUTRAL.len());
    assert!(files.iter().all(|file| !file.ends_with("tests.rs")));
}

/// Lifecycle vocabulary reaches the boundary check, including custom adapter spellings.
#[test]
fn the_boundary_check_rejects_mock_lifecycle_names() {
    let custom = super::Dialect {
        mock_lifecycle: &[(
            "customReset",
            super::MockOperation::InstanceReset(super::MockReset::Reset),
        )],
        ..DIALECT
    };
    for dialect in [&DIALECT, &custom] {
        let names: HashSet<&str> = dialect.names().collect();
        assert!(!dialect.mock_lifecycle.is_empty());
        for (name, _) in dialect.mock_lifecycle {
            let planted = string_literals(&format!(r#"let operation = "{name}";"#));
            assert_eq!(violations(&planted, &names), [*name]);
        }
        let excluded: Vec<_> = dialect
            .mock_history_path
            .iter()
            .chain(dialect.mock_history_assertions)
            .map(|name| (*name).to_owned())
            .collect();
        assert!(!excluded.is_empty());
        assert_eq!(violations(&excluded, &names), ["mock"]);
    }
}

#[test]
fn the_vitest_dialect_declares_the_documented_api() {
    let registrations: Vec<_> = DIALECT
        .registrations
        .iter()
        .map(|registration| registration.name)
        .collect();
    assert_eq!(
        registrations,
        [
            "test",
            "it",
            "describe",
            "suite",
            "bench",
            "beforeAll",
            "beforeEach",
            "afterEach",
            "afterAll",
            "aroundEach",
            "aroundAll",
            "onTestFinished",
            "onTestFailed",
        ]
    );
    let chain: Vec<_> = DIALECT.chain.iter().map(|member| member.name).collect();
    assert_eq!(
        chain,
        [
            "skip",
            "only",
            "todo",
            "fails",
            "concurrent",
            "sequential",
            "shuffle",
            "skipIf",
            "runIf",
            "each",
            "for",
            "extend",
            "override",
            "scoped",
        ]
    );
    assert_eq!(DIALECT.scheduling_options, ["timeout", "retry"]);
    assert_eq!(DIALECT.repeat_option, "repeats");
    assert_eq!(DIALECT.name_observing_matchers, ["Snapshot"]);
    assert_eq!(DIALECT.api_modules, ["vitest"]);
    assert_eq!(DIALECT.in_source_member, Some("vitest"));
}

#[test]
fn every_name_is_declared_once() {
    let mut seen = HashSet::new();
    for name in DIALECT
        .registrations
        .iter()
        .map(|registration| registration.name)
        .chain(DIALECT.namespaces.iter().map(|namespace| namespace.name))
        .chain(DIALECT.chain.iter().map(|member| member.name))
    {
        assert!(seen.insert(name), "{name} is declared twice");
    }
}

#[test]
fn aliases_share_what_they_register() {
    for registration in DIALECT.registrations {
        let canonical = DIALECT
            .registration(registration.canonical)
            .unwrap_or_else(|| panic!("{} has no canonical entry", registration.name));
        assert_eq!(
            canonical.registers, registration.registers,
            "{}",
            registration.name
        );
        assert_eq!(
            canonical.canonical, canonical.name,
            "{} is canonical for itself",
            canonical.name
        );
    }
    assert_eq!(
        DIALECT
            .registration("it")
            .map(|registration| registration.canonical),
        Some("test")
    );
    assert_eq!(
        DIALECT
            .registration("suite")
            .map(|registration| registration.canonical),
        Some("describe")
    );
    assert_eq!(DIALECT.namespace("vitest"), Some("vi"));
}

#[test]
fn lookups_answer_by_meaning() {
    assert_eq!(DIALECT.hook("aroundEach"), Some(HookTiming::AroundEach));
    assert_eq!(DIALECT.hook("test"), None);
    assert_eq!(DIALECT.hook("unknown"), None);
    assert_eq!(
        DIALECT
            .registration("bench")
            .map(|registration| registration.registers),
        Some(Registers::Bench)
    );
    assert_eq!(
        DIALECT.chain_member("each"),
        Some(Chain::Table(TableRows::Spread))
    );
    assert_eq!(
        DIALECT.chain_member("for"),
        Some(Chain::Table(TableRows::Whole))
    );
    assert_eq!(DIALECT.chain_member("only"), Some(Chain::Focus));
    assert_eq!(DIALECT.chain_member("expect"), None);
    assert_eq!(DIALECT.namespace("test"), None);
    assert!(DIALECT.is_api_module("vitest"));
    assert!(!DIALECT.is_api_module("vitest/config"));
}

#[test]
fn the_current_framework_is_vitest_with_its_documented_defaults() {
    assert!(std::ptr::eq(current().dialect(), &DIALECT));
    let defaults = current().file_defaults();
    assert_eq!(defaults.include, vitest::DEFAULT_INCLUDE_GLOBS);
    assert_eq!(
        defaults.typecheck_include,
        vitest::DEFAULT_TYPECHECK_INCLUDE_GLOBS
    );
    assert_eq!(
        defaults.benchmark_include,
        vitest::DEFAULT_BENCHMARK_INCLUDE_GLOBS
    );
    assert_eq!(
        defaults.benchmark_exclude,
        vitest::DEFAULT_BENCHMARK_EXCLUDE_GLOBS
    );
    assert_eq!(defaults.exclude, vitest::DEFAULT_EXCLUDE_GLOBS);
    assert!(defaults.include.contains(&"**/*.test.ts"));
    assert_eq!(
        crate::discovery::DEFAULT_INCLUDE_GLOBS,
        vitest::DEFAULT_INCLUDE_GLOBS
    );
}

/// A `$` value longer than 40 UTF-16 units is displayed as Vitest 5.0.5 displays it: its first 39 units
/// and `…`, dropping a surrogate pair the cut would split. Each value is cut on its own.
#[test]
fn long_dollar_values_render_truncated_as_vitest_displays_them() {
    let render = |pattern: &str, name: String| {
        let mut fields = serde_json::Map::new();
        fields.insert("name".to_owned(), serde_json::Value::String(name));
        fields.insert("tag".to_owned(), serde_json::Value::String("x".to_owned()));
        let row = serde_json::Value::Object(fields.clone());
        (DIALECT.render_display_title)(pattern, &[Some(row)], Some(&fields), 0)
    };
    let cases = [
        ("a".repeat(40), "a".repeat(40)),
        ("b".repeat(41), format!("{}…", "b".repeat(39))),
        (
            format!("{}😀dd", "c".repeat(38)),
            format!("{}…", "c".repeat(38)),
        ),
        (
            format!("{}😀", "e".repeat(39)),
            format!("{}…", "e".repeat(39)),
        ),
        (
            format!("{}😀", "f".repeat(37)),
            format!("{}😀", "f".repeat(37)),
        ),
    ];
    for (name, shown) in cases {
        assert_eq!(
            render("$name", name.clone()).as_deref(),
            Some(shown.as_str()),
            "{name}"
        );
    }
    assert_eq!(
        render("$name / $tag", "n".repeat(41)).as_deref(),
        Some(format!("{}… / x", "n".repeat(39)).as_str())
    );
    let positional = (DIALECT.render_display_title)(
        "$0 row",
        &[Some(serde_json::Value::String("b".repeat(41)))],
        None,
        0,
    );
    assert_eq!(positional, Some(format!("{}… row", "b".repeat(39))));
    // A project may change the display limit, so a cut value never names a test for comparison.
    let fields = serde_json::Map::from_iter([(
        "name".to_owned(),
        serde_json::Value::String("a".repeat(41)),
    )]);
    let row = serde_json::Value::Object(fields.clone());
    assert_eq!(
        (DIALECT.render_title)("$name", &[Some(row)], Some(&fields), 0),
        None
    );
}

/// A pattern past 4,096 bytes renders nothing in any mode, even where substitution would shrink
/// it under the output limit; one at the limit still renders.
#[test]
fn a_pattern_past_the_title_limit_renders_nothing() {
    for render in [DIALECT.render_title, DIALECT.render_display_title] {
        assert_eq!(
            render(&"%#".repeat(2_048), &[], None, 0),
            Some("0".repeat(2_048))
        );
        assert_eq!(render(&"%#".repeat(2_049), &[], None, 0), None);
    }
    let row = |pattern: &str| {
        (DIALECT.render_values)(
            pattern,
            &[],
            None,
            0,
            crate::framework::TitleMode::Row,
            crate::framework::Formatting::Vitest5,
        )
    };
    assert_eq!(row(&"%#".repeat(2_048)), Some("0".repeat(2_048)));
    assert_eq!(row(&"%#".repeat(2_049)), None);
}

/// Rendering a hostile title gives what the limits allow: 90 cut values stay under the output
/// limit, and whole values past it render nothing.
#[test]
fn hostile_title_rendering_stays_within_the_limits() {
    let (long, short) = hostile_titles();
    assert_eq!(long(), Some(format!("{}… ", "0".repeat(39)).repeat(90)));
    assert_eq!(short(), None);
}

/// The work [`hostile_title_rendering_stays_within_the_limits`] does is bounded by the limits, not
/// by the values: each `$` reads at most 41 units of its value, and a rendering stops once it
/// passes the output limit. Each shape takes seconds in a debug build when either bound is lost.
/// Wall time depends on the machine, so this runs on request, as the revert proof does.
#[test]
#[ignore = "timing: run with --ignored"]
fn hostile_title_rendering_does_bounded_work() {
    let (long, short) = hostile_titles();
    let started = std::time::Instant::now();
    assert!(long().is_some());
    for _ in 0..2_000 {
        assert_eq!(short(), None);
    }
    let elapsed = started.elapsed();
    assert!(elapsed.as_secs() < 3, "{elapsed:?}");
}

/// Two display renderings: 90 `$n` over a 16 MiB value, and 1,365 `$n` over 40-unit values.
fn hostile_titles() -> (impl Fn() -> Option<String>, impl Fn() -> Option<String>) {
    let display = |value: String, pattern: String| {
        let fields =
            serde_json::Map::from_iter([("n".to_owned(), serde_json::Value::String(value))]);
        let row = serde_json::Value::Object(fields.clone());
        move || (DIALECT.render_display_title)(&pattern, &[Some(row.clone())], Some(&fields), 0)
    };
    (
        display("0".repeat(16 << 20), "$n ".repeat(90)),
        display("0".repeat(40), "$n ".repeat(1_365)),
    )
}

/// Each measured major has its own formatting; any other major is unmeasured, and none is unknown.
#[test]
fn a_major_selects_its_formatting() {
    use super::Formatting;
    for (major, formatting) in [
        (Some(3), Formatting::Vitest3),
        (Some(4), Formatting::Vitest4),
        (Some(5), Formatting::Vitest5),
        (Some(2), Formatting::Unmeasured),
        (Some(6), Formatting::Unmeasured),
        (None, Formatting::Unknown),
    ] {
        assert_eq!(Formatting::of(major), formatting, "{major:?}");
    }
}

/// `$` and `%o` titles as each major collected them (Vitest 3.2.7, 4.1.12, 5.1.0): 4 and 3 quote and
/// escape strings through `inspect` and spell `0` as `+0`, except a positional `$0`, which 3.0
/// leaves literal; an unknown major proves only titles every major renders alike, and an
/// unmeasured one none with a substitution.
#[test]
fn titles_render_as_each_major_collects_them() {
    use super::{Formatting, TitleMode, TitleValue};
    use serde_json::json;
    let render = |pattern: &str, value: serde_json::Value, mode, formatting| {
        let fields =
            std::collections::HashMap::from([("v".to_owned(), TitleValue::Json(value.clone()))]);
        (DIALECT.render_values)(
            pattern,
            &[Some(TitleValue::Json(value))],
            Some(&fields),
            0,
            mode,
            formatting,
        )
    };
    let comparison =
        |pattern, value, formatting| render(pattern, value, TitleMode::Comparison, formatting);
    let a = |n: usize| "a".repeat(n);
    for (pattern, value, five, four) in [
        (
            "n $v",
            json!("abc"),
            Some("n abc".to_owned()),
            Some("n 'abc'".to_owned()),
        ),
        (
            "$v",
            json!("it's"),
            Some("it's".to_owned()),
            Some(r"'it\'s'".to_owned()),
        ),
        (
            "$v",
            json!("a\nb\u{8}\u{1}"),
            Some("a\nb\u{8}\u{1}".to_owned()),
            Some("'a\\nb\\b\\u0001'".to_owned()),
        ),
        (
            "$v",
            json!("\u{7f}\u{ad}\u{2028}"),
            Some("\u{7f}\u{ad}\u{2028}".to_owned()),
            Some("'\\u007f\\u00ad\\u2028'".to_owned()),
        ),
        (
            "$v",
            json!("\u{feff}\u{fffd}fffd\u{fffd}d800"),
            Some("\u{feff}\u{fffd}fffd\u{fffd}d800".to_owned()),
            Some("'\\ufeff\\ufffd\u{fffd}d800'".to_owned()),
        ),
        (
            "$v",
            json!("a\\b\u{a0}\u{ac}\u{200b}\u{2030}😀"),
            Some("a\\b\u{a0}\u{ac}\u{200b}\u{2030}😀".to_owned()),
            Some("'a\\b\u{a0}\u{ac}\u{200b}\u{2030}😀'".to_owned()),
        ),
        (
            "$0",
            json!("x"),
            Some("x".to_owned()),
            Some("'x'".to_owned()),
        ),
        ("$v", json!(0), Some("0".to_owned()), Some("+0".to_owned())),
        ("%o", json!(0), Some("0".to_owned()), Some("+0".to_owned())),
        (
            "$v",
            json!(true),
            Some("true".to_owned()),
            Some("true".to_owned()),
        ),
        (
            "$v",
            json!(42),
            Some("42".to_owned()),
            Some("42".to_owned()),
        ),
        (
            "%s",
            json!("abc"),
            Some("abc".to_owned()),
            Some("abc".to_owned()),
        ),
        (
            "%d",
            json!(null),
            Some("0".to_owned()),
            Some("0".to_owned()),
        ),
        // Quoted, 38 units fill the limit; 39 pass it, so no name is proved on 4.
        (
            "$v",
            json!(a(38)),
            Some(a(38)),
            Some(format!("'{}'", a(38))),
        ),
        ("$v", json!(a(39)), Some(a(39)), None),
        ("$v", json!(a(41)), None, None),
    ] {
        assert_eq!(
            comparison(pattern, value.clone(), Formatting::Vitest5),
            five,
            "{pattern} {value} on 5"
        );
        assert_eq!(
            comparison(pattern, value.clone(), Formatting::Vitest4),
            four,
            "{pattern} {value} on 4"
        );
        // Vitest 3.0 leaves a positional `$0` literal and 3.1 substitutes it.
        let three = if pattern == "$0" { None } else { four.clone() };
        assert_eq!(
            comparison(pattern, value.clone(), Formatting::Vitest3),
            three,
            "{pattern} {value} on 3"
        );
        let agreed = if five == four { five.clone() } else { None };
        assert_eq!(
            comparison(pattern, value.clone(), Formatting::Unknown),
            agreed,
            "{pattern} {value} unknown"
        );
        assert_eq!(
            comparison(pattern, value.clone(), Formatting::Unmeasured),
            None,
            "{pattern} {value} unmeasured"
        );
    }
    assert_eq!(
        comparison("plain", json!(1), Formatting::Unmeasured),
        Some("plain".to_owned())
    );
    // The measured cut: `'`, 37 units, `…'`; refused when the cut would have to cross an escape.
    for n in [39, 41] {
        assert_eq!(
            render("$v", json!(a(n)), TitleMode::Display, Formatting::Vitest4),
            Some(format!("'{}…'", a(37)))
        );
    }
    assert_eq!(
        render(
            "$v",
            json!(format!("{}'", a(40))),
            TitleMode::Display,
            Formatting::Vitest4
        ),
        None
    );
    assert_eq!(
        render(
            "$v",
            json!(format!("{}é", a(40))),
            TitleMode::Display,
            Formatting::Vitest4
        ),
        None
    );
}

/// A member is present on the file's measured major only; an unknown major has what some measured
/// major has; an unmeasured one leaves every other member unresolved. A member one release of a
/// major has is present on that major.
#[test]
fn presence_answers_per_measured_major() {
    use super::{Formatting, Holder, Presence};
    use Formatting::{Unknown, Unmeasured, Vitest3, Vitest4, Vitest5};
    use Presence::{Absent, Present, Unresolved};
    for (holder, name, major, expected) in [
        // JavaScript's own, on every function, whatever the major.
        (Holder::Test, "bind", Unmeasured, Present),
        (Holder::Leaf, "name", Vitest5, Present),
        (Holder::Namespace, "name", Vitest5, Absent),
        // `expect`, a table's runner and some leaves are arrow functions.
        (Holder::Test, "prototype", Vitest3, Present),
        (Holder::Suite, "prototype", Vitest5, Present),
        (Holder::Leaf, "prototype", Vitest5, Unresolved),
        (Holder::Leaf, "prototype", Unknown, Unresolved),
        (Holder::Expect, "prototype", Vitest4, Absent),
        (Holder::Rows, "prototype", Unknown, Absent),
        (Holder::Rows, "bind", Vitest5, Present),
        (Holder::Namespace, "prototype", Vitest4, Absent),
        // Vitest 3's test function carries no hooks.
        (Holder::Test, "aroundEach", Vitest3, Absent),
        (Holder::Test, "aroundEach", Vitest4, Present),
        (Holder::Test, "aroundEach", Unknown, Present),
        (Holder::Test, "aroundEach", Unmeasured, Present),
        // Vitest 3.0 and 3.1 export `runOnce`; 4.0's test function has `setContext`.
        (Holder::Namespace, "runOnce", Vitest3, Present),
        (Holder::Namespace, "runOnce", Vitest4, Absent),
        (Holder::Test, "setContext", Vitest4, Present),
        (Holder::Test, "setContext", Vitest5, Absent),
        // Vitest 5 dropped `sequential` and the `bench` export.
        (Holder::Test, "sequential", Vitest4, Present),
        (Holder::Test, "sequential", Vitest5, Absent),
        (Holder::Namespace, "bench", Vitest4, Present),
        (Holder::Namespace, "bench", Vitest5, Absent),
        (Holder::Bench, "skip", Vitest5, Absent),
        (Holder::Expect, "schemaMatching", Vitest3, Absent),
        (Holder::Expect, "schemaMatching", Vitest4, Present),
        (Holder::Suite, "shuffle", Vitest5, Present),
        (Holder::Leaf, "each", Unknown, Absent),
        // No measured major has it.
        (Holder::Test, "nope", Vitest4, Absent),
        (Holder::Test, "nope", Unknown, Absent),
        (Holder::Test, "nope", Unmeasured, Unresolved),
    ] {
        assert_eq!(
            DIALECT.presence(holder, name, major),
            expected,
            "{holder:?}.{name} on {major:?}"
        );
    }
}

/// The member tables agree with the dialect's other measured facts: a chain member and a test
/// member are on some major's function, and Vitest 4's `bench` has what `bench_members` says.
#[test]
fn member_tables_hold_the_dialects_other_facts() {
    use super::{Formatting, Holder, Presence};
    let present = |holder, name, major| DIALECT.presence(holder, name, major) == Presence::Present;
    assert_eq!(DIALECT.members.len(), 3);
    for member in DIALECT.chain {
        assert!(
            present(Holder::Test, member.name, Formatting::Unknown)
                || present(Holder::Suite, member.name, Formatting::Unknown),
            "chain member {}",
            member.name
        );
    }
    for name in DIALECT.test_members {
        assert!(present(Holder::Test, name, Formatting::Vitest4), "{name}");
    }
    for name in DIALECT.bench_members.iter().chain(DIALECT.bench_conditions) {
        assert!(present(Holder::Bench, name, Formatting::Vitest4), "{name}");
    }
    for registration in DIALECT.registrations {
        assert!(
            present(Holder::Namespace, registration.name, Formatting::Unknown),
            "{}",
            registration.name
        );
    }
}
