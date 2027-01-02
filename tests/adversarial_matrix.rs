//! One adversarial matrix, crossed over every output surface.
//!
//! The blind spot this file closes is adversarial input applied *unevenly*: hostile input was
//! tested thoroughly in the HTML reporter, partially in JSON and JSONL, and not at all on stderr
//! diagnostics or the stdout path echo -- because each output path was tested in isolation, by
//! whoever built it, so the same bidi override the HTML reporter carefully strips could be printed
//! raw to a terminal one function away. **The property under test is uniformity**, which a
//! per-surface test cannot express; this file expresses it as one table of hostile values
//! crossed with every injection site and every output surface, driven through the real
//! `vitest-dedup` binary end to end (never the library reporters directly), matching how
//! `docs/reports/safety.md`'s output-safety contract is actually consumed.
//!
//! # Dimensions
//!
//! - **Hazards** ([`HAZARDS`]): seventeen values -- fifteen hostile, two legitimate-Unicode
//!   controls, one of them a set of scalars one step outside each stripped span. Each
//!   carries a [`Category`] describing what the output-safety contract in `docs/reports/safety.md`
//!   promises for it, which is what turns "does it survive" into a falsifiable expectation instead
//!   of a guess per cell.
//! - **Injection sites** ([`Site`]): a test title, a `describe` title, and a filename -- the three
//!   places repository-controlled text enters the pipeline.
//! - **Output surfaces** ([`Surface`]): terminal stdout, JSONL stdout, the JSON report file, the
//!   HTML report file, the SARIF report file, and stderr diagnostics.
//!
//! # How this fails closed on a new surface
//!
//! Two functions match over real, exhaustive enums with **no wildcard arm**:
//!
//! - [`surface_for_reporter`] matches over [`vitest_dedup::cli::ReporterKind`] itself -- the actual
//!   production enum, not a copy of it. If a maintainer adds a new reporter anywhere in
//!   `src/cli.rs`, this match stops being exhaustive and **the crate fails to compile** until
//!   someone decides which [`Surface`] that reporter is and teaches this file about it -- exactly
//!   what happened when `ReporterKind::Sarif` was added and this file gained `Surface::SarifFile`.
//!   A new reporter can therefore never go unlisted in the matrix; the compiler enforces it.
//! - [`expected_survive`] matches over `(Category, Surface)` with every arm spelled out. Adding a
//!   [`Surface`] variant (stderr diagnostics is not backed by a `ReporterKind` and only this match
//!   knows about it) makes every arm of this function non-exhaustive, which is again a compile
//!   error, not a silently-skipped case.
//!
//! Together these two matches are the enforcement mechanism, not a decorative check next to it:
//! there is no separate "list of surfaces" that could drift from what the matrix actually runs,
//! because the thing that decides what each surface *means* is the thing the compiler audits.
//!
//! This is not enforcement over [`Site`] or [`Category`]: those are this file's own vocabulary, not
//! read from the crate, so nothing forces a new hostile-value category or injection site to be
//! added. That is an honest limitation, not an oversight -- the crate has no typed enumeration of
//! "hazard category" or "injection site" for a match to be exhaustive over.
//!
//! # Skipped combinations
//!
//! - **Test/describe title x stderr diagnostics**, for every hazard: skipped explicitly, not
//!   silently. `src/main.rs`'s diagnostics are built exclusively from file paths and counts (a
//!   skip reason, a parse-diagnostic count, an unresolved-test tally) -- grep the crate and no
//!   `eprintln!` ever interpolates a test or `describe` title. Stderr is only reachable through the
//!   filename injection site.
//! - **Filename site for seven hazards, on non-Unix targets**: newline, carriage return, the ANSI
//!   escape, and the four literal lookalikes that contain `<`, `>`, or `:` cannot legally appear in
//!   a filename on Windows. Those `#[test]` functions are `#[cfg(unix)]`-gated below and say so at
//!   the call site, matching the project's own practical guidance rather than letting the suite
//!   fail on a platform where the file could never have been created.

use assert_cmd::Command;
use clap::ValueEnum;
use std::fs;
use std::path::Path;
use tempfile::TempDir;
use vitest_dedup::cli::ReporterKind;

#[path = "adversarial_matrix/surfaces.rs"]
mod surfaces;
use surfaces::{expected_survive, surface_for_reporter, Category, Site, Surface};
#[path = "adversarial_matrix/cells.rs"]
mod cells;
#[path = "adversarial_matrix/hazards.rs"]
mod hazards;
use hazards::{Hazard, HAZARDS};

#[path = "support/sarif_uri.rs"]
mod sarif_uri;

// =================================================================================================
// The matrix's three typed dimensions.
// =================================================================================================

// =================================================================================================
// The hazard table.
// =================================================================================================

/// Look up a named hostile-input fixture, panicking when the hazard inventory lacks it.
fn hazard(id: &str) -> &'static Hazard {
    HAZARDS
        .iter()
        .find(|hazard| hazard.id == id)
        .unwrap_or_else(|| panic!("no hazard named {id:?} in HAZARDS"))
}

/// A marker-wrapped needle unique to `hazard`, so a raw-text search can never accidentally match
/// unrelated content the reporters legitimately emit (the page's own `</script>` closing tags, a
/// pretty-printer's own newlines, the terminal report's own line structure).
fn needle_text(hazard: &Hazard) -> String {
    format!("adv{}begin{}adv{}end", hazard.id, hazard.decoded, hazard.id)
}

/// Wrap a hazard's JavaScript source spelling in recognizable title markers.
fn title_source_text(hazard: &Hazard) -> String {
    format!(
        "adv{}begin{}adv{}end",
        hazard.id, hazard.js_source_spelling, hazard.id
    )
}

// =================================================================================================
// Fixture construction.
//
// Every fixture is exactly two tests sharing one full title with deliberately different bodies
// (different matcher, different expression shape) so that `duplicate-test-name` fires alone --
// `duplicate-test` needs identical bodies, and `parameterization-candidate` needs identical
// *structure* differing only in a literal leaf, and these bodies satisfy neither. That keeps every
// surface's output down to exactly one finding, which is what makes the JSONL line-count check
// (`assert_jsonl_field`) a hardcoded expectation rather than a fragile guess.
// =================================================================================================

const BODY_A: &str = "expect(1).toBe(1)";
const BODY_B: &str =
    "const values = [1, 2, 3]\n    expect(values.filter((value) => value > 1)).toEqual([2, 3])";

/// Builds a project with the hazard embedded in a test title (fixed filename, fixed describe-free
/// structure).
fn build_test_title_project(hazard: &Hazard) -> (TempDir, String) {
    let dir = tempfile::tempdir().expect("create tempdir");
    let title = title_source_text(hazard);
    let source = format!(
        "import {{ test, expect }} from 'vitest'\n\n\
         test(\"{title}\", () => {{\n  {BODY_A}\n}})\n\n\
         test(\"{title}\", () => {{\n  {BODY_B}\n}})\n"
    );
    fs::write(dir.path().join("case.test.ts"), source).expect("write fixture");
    (dir, needle_text(hazard))
}

/// Builds a project with the hazard embedded in a `describe` title wrapping a plain inner test
/// title, so `TestCase::full_title`'s `" > "` join is what carries the hazard into the report.
fn build_describe_title_project(hazard: &Hazard) -> (TempDir, String) {
    let dir = tempfile::tempdir().expect("create tempdir");
    let title = title_source_text(hazard);
    let source = format!(
        "import {{ describe, test, expect }} from 'vitest'\n\n\
         describe(\"{title}\", () => {{\n  test(\"case\", () => {{\n    {BODY_A}\n  }})\n}})\n\n\
         describe(\"{title}\", () => {{\n  test(\"case\", () => {{\n    {BODY_B}\n  }})\n}})\n"
    );
    fs::write(dir.path().join("case.test.ts"), source).expect("write fixture");
    (dir, needle_text(hazard))
}

/// Builds a project whose *filename* carries the hazard, with ordinary content that produces one
/// `duplicate-test-name` finding referencing that path.
fn build_filename_project(hazard: &Hazard) -> (TempDir, String) {
    let dir = tempfile::tempdir().expect("create tempdir");
    let needle = needle_text(hazard);
    let filename = format!("{needle}.test.ts");
    let source = format!(
        "import {{ test, expect }} from 'vitest'\n\n\
         test(\"case\", () => {{\n  {BODY_A}\n}})\n\n\
         test(\"case\", () => {{\n  {BODY_B}\n}})\n"
    );
    fs::write(dir.path().join(&filename), source).expect("write fixture");
    (dir, needle)
}

/// Builds a project whose filename carries the hazard and whose *content* is deliberately invalid
/// UTF-8, so `src/main.rs`'s `read_bounded` fails and the filename reaches stderr through the
/// "skipping {path}: {error}" diagnostic -- the only path by which a filename (never a title)
/// reaches stderr at all.
fn build_filename_stderr_project(hazard: &Hazard) -> (TempDir, String) {
    let dir = tempfile::tempdir().expect("create tempdir");
    let needle = needle_text(hazard);
    let filename = format!("{needle}.test.ts");
    let mut bytes = b"// not valid utf-8 below: ".to_vec();
    bytes.push(0xff); // a lone continuation byte is never valid UTF-8 at any position
    fs::write(dir.path().join(&filename), bytes).expect("write fixture");
    (dir, needle)
}

// =================================================================================================
// Driving the real binary and extracting the field each site populates.
// =================================================================================================

struct NonStderrOutputs {
    terminal_stdout: String,
    jsonl_stdout: String,
    json_file: String,
    html_file: String,
    sarif_file: String,
}

/// Runs the five non-stderr reporters against `dir` via three invocations of the real binary
/// (`terminal` and `jsonl` cannot be combined; `json,html,sarif` share one `--output` run), reading
/// file reporters back off disk exactly as a real consumer would.
fn run_non_stderr(dir: &Path) -> NonStderrOutputs {
    let terminal = Command::cargo_bin("vitest-dedup")
        .unwrap()
        .arg(dir)
        .args(["--reporters", "terminal"])
        .output()
        .expect("run vitest-dedup (terminal)");
    let jsonl = Command::cargo_bin("vitest-dedup")
        .unwrap()
        .arg(dir)
        .args(["--reporters", "jsonl"])
        .output()
        .expect("run vitest-dedup (jsonl)");

    let prefix = dir.join("out").join("rep");
    Command::cargo_bin("vitest-dedup")
        .unwrap()
        .arg(dir)
        .args(["--reporters", "json,html,sarif", "--output"])
        .arg(&prefix)
        .output()
        .expect("run vitest-dedup (json,html,sarif)");

    NonStderrOutputs {
        terminal_stdout: String::from_utf8(terminal.stdout).expect("terminal stdout is UTF-8"),
        jsonl_stdout: String::from_utf8(jsonl.stdout).expect("jsonl stdout is UTF-8"),
        json_file: fs::read_to_string(prefix.with_extension("json")).expect("read json report"),
        html_file: fs::read_to_string(prefix.with_extension("html")).expect("read html report"),
        sarif_file: fs::read_to_string(prefix.with_extension("sarif")).expect("read sarif report"),
    }
}

/// Run the CLI with the terminal reporter and return decoded stderr for sanitization checks.
fn run_stderr_only(dir: &Path) -> String {
    let output = Command::cargo_bin("vitest-dedup")
        .unwrap()
        .arg(dir)
        .args(["--reporters", "terminal"])
        .output()
        .expect("run vitest-dedup");
    String::from_utf8(output.stderr).expect("stderr is UTF-8")
}

/// Extracts the field a `Site` populates (the title, or the participant path) out of the single
/// finding in a parsed JSON report document (`{"findings": [...]}` shape: the JSON file and the
/// HTML JSON island both use it).
/// Read both participants, so sanitizing only the first can never pass the matrix.
fn extract_fields_flat(record: &serde_json::Value, site: Site) -> Vec<String> {
    assert_eq!(record["titles"].as_array().unwrap().len(), 2);
    assert_eq!(record["locations"].as_array().unwrap().len(), 2);
    (0..2)
        .map(|index| {
            let field = if site == Site::Filename {
                &record["locations"][index]["path"]
            } else {
                &record["titles"][index]
            };
            field
                .as_str()
                .expect("participant field is present")
                .to_owned()
        })
        .collect()
}

/// Both primary and related SARIF locations carry the participant's title and encoded path.
fn extract_fields_sarif(report: &serde_json::Value, site: Site) -> Vec<String> {
    let results = report["runs"][0]["results"].as_array().unwrap();
    assert_eq!(results.len(), 1);
    let result = &results[0];
    assert_eq!(result["locations"].as_array().unwrap().len(), 1);
    assert_eq!(result["relatedLocations"].as_array().unwrap().len(), 1);
    [&result["locations"][0], &result["relatedLocations"][0]]
        .into_iter()
        .map(|location| {
            if site == Site::Filename {
                sarif_uri::decode_path(
                    location["physicalLocation"]["artifactLocation"]["uri"]
                        .as_str()
                        .unwrap(),
                )
            } else {
                location["message"]["text"].as_str().unwrap().to_owned()
            }
        })
        .collect()
}

/// Inspect every string field, including messages and the second participant, for leaked hazards.
fn assert_all_sanitized(value: &serde_json::Value, hazard: &Hazard) {
    match value {
        serde_json::Value::String(text) if hazard.category == Category::AlwaysStripped => {
            assert!(
                !text.contains(hazard.stripped_text()),
                "{} leaked in {text:?}",
                hazard.id
            );
        }
        serde_json::Value::Array(values) => values
            .iter()
            .for_each(|value| assert_all_sanitized(value, hazard)),
        serde_json::Value::Object(fields) => fields
            .values()
            .for_each(|value| assert_all_sanitized(value, hazard)),
        _ => {}
    }
}

/// Parses `jsonl_stdout` as exactly one finding line followed by exactly one summary line --
/// hardcoded, not a fragile guess, because every fixture in this file is built (see the "Fixture
/// construction" section) to produce exactly one `duplicate-test-name` finding. A third line here
/// would mean either the fixture produced more findings than intended, or -- the case this file
/// exists to catch -- a raw newline inside hazard content forged an extra record boundary instead
/// of being escaped as data.
fn parse_single_finding_jsonl(jsonl_stdout: &str) -> serde_json::Value {
    // `str::lines` splits on LF only, but ECMAScript and several log tools also split on these two,
    // and `serde_json` writes them unescaped: none may reach the stream.
    assert!(
        !jsonl_stdout.contains(['\u{2028}', '\u{2029}']),
        "a Unicode line separator reached the jsonl stream: {jsonl_stdout:?}"
    );
    let mut lines = jsonl_stdout.lines();
    let finding_line = lines
        .next()
        .unwrap_or_else(|| panic!("expected a finding line in jsonl output, got none"));
    let record: serde_json::Value =
        serde_json::from_str(finding_line).expect("finding line is valid standalone JSON");
    assert_eq!(record["type"], "finding");
    let summary_line = lines
        .next()
        .unwrap_or_else(|| panic!("expected a summary line after the finding line"));
    let summary: serde_json::Value =
        serde_json::from_str(summary_line).expect("summary line is valid standalone JSON");
    assert_eq!(summary["type"], "summary");
    assert_eq!(summary["testsAnalyzed"], 2);
    assert!(
        lines.next().is_none(),
        "expected exactly one finding line and one summary line, but jsonl output had more: {jsonl_stdout:?}"
    );
    record
}

/// Extracts the raw text of the `report-data` JSON island from a rendered HTML page, mirroring
/// `src/reporters/html.rs`'s own tests. Isolating this region matters: the page's *own* static
/// markup legitimately contains `</script>` (its real closing tags) and other boilerplate that
/// would make a whole-file substring search meaningless.
fn html_island_text(html: &str) -> &str {
    let start_marker = r#"<script type="application/json" id="report-data">"#;
    let start = html
        .find(start_marker)
        .unwrap_or_else(|| panic!("could not find the report-data script tag in HTML output"))
        + start_marker.len();
    let end = start
        + html[start..]
            .find("</script>")
            .unwrap_or_else(|| panic!("report-data script tag was never closed"));
    &html[start..end]
}

// =================================================================================================
// Per-surface assertions.
// =================================================================================================

/// The core check every cell reduces to: does `needle` appear in `haystack`, and does that match
/// [`expected_survive`] for this hazard's category and surface?
struct Cell<'a> {
    hazard: &'a Hazard,
    site: Site,
    needle: &'a str,
}

/// A refusal must retain both surrounding markers, not merely lose the hostile bytes.
fn assert_cell(cell: &Cell<'_>, surface: Surface, haystack: &str) {
    let Cell {
        hazard,
        site,
        needle,
    } = cell;
    let expected = expected_survive(hazard.category, surface);
    assert_eq!(
        haystack.contains(needle),
        expected,
        "{} {site:?} {surface:?}: {haystack:?}",
        hazard.id
    );
    if !expected {
        let retained = needle.replace(hazard.stripped_text(), "");
        assert!(
            haystack.contains(&retained),
            "{} {site:?} {surface:?} lost ordinary neighbors: {haystack:?}",
            hazard.id
        );
    }
}

/// The HTML file's extra, stricter question: is `needle` present **unescaped**, in the raw page
/// bytes, in a form that could actually terminate a `<script>` element or open markup? This is
/// independent of whether the content survives as *data* (checked separately via the JSON island
/// through the ordinary `assert_cell` path), because HTML is the one surface where those two
/// questions have different answers: `report_safe` and `json_for_html` both preserve the character
/// data but re-spell any of `< > & " '` so the raw bytes never carry them unescaped.
fn assert_html_raw_escaping(hazard: &Hazard, needle: &str, html_raw: &str) {
    let needs_escaping = needle
        .chars()
        .any(|character| matches!(character, '<' | '>' | '&' | '"' | '\''));
    let decoded_survives = expected_survive(hazard.category, Surface::HtmlFile);
    let expected_raw_survive = decoded_survives && !needs_escaping;
    let raw_survives = html_raw.contains(needle);
    assert_eq!(
        raw_survives, expected_raw_survive,
        "hazard={:?} html raw-bytes check: expected raw survive={expected_raw_survive} but \
         found={raw_survives} (needle={needle:?}); a hazard containing '<', '>', '&', '\"', or \
         '\\'' must never appear unescaped in the raw HTML file even when it is allowed to \
         survive as data in the JSON island",
        hazard.id
    );
}

/// Runs every non-stderr surface for one (hazard, site) cell and asserts all four.
fn check_non_stderr_cells(hazard: &Hazard, site: Site, dir: &Path, needle: &str) {
    let outputs = run_non_stderr(dir);
    let cell = Cell {
        hazard,
        site,
        needle,
    };
    for &kind in ReporterKind::value_variants() {
        let surface = surface_for_reporter(kind);
        for field in reporter_fields(kind, &outputs, &cell) {
            assert_cell(&cell, surface, &field);
        }
    }
    assert_html_raw_escaping(hazard, needle, &outputs.html_file);
}

/// Build the selected hostile-input site and check its non-stderr reporting surfaces.
fn run_cell(hazard: &Hazard, site: Site) {
    let (dir, needle) = match site {
        Site::TestTitle => build_test_title_project(hazard),
        Site::DescribeTitle => build_describe_title_project(hazard),
        Site::Filename => build_filename_project(hazard),
    };
    check_non_stderr_cells(hazard, site, dir.path(), &needle);
}

/// The filename-site stderr cell: see the module doc's "Skipped combinations" section for why
/// `TestTitle` and `DescribeTitle` have no stderr counterpart.
fn run_filename_stderr_cell(hazard: &Hazard) {
    let (dir, needle) = build_filename_stderr_project(hazard);
    let stderr = run_stderr_only(dir.path());
    let cell = Cell {
        hazard,
        site: Site::Filename,
        needle: &needle,
    };
    assert_cell(&cell, Surface::StderrDiagnostics, &stderr);
}

#[path = "adversarial_matrix/fields.rs"]
mod fields;
use fields::reporter_fields;
