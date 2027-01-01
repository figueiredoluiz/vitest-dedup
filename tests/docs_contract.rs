//! Documentation-contract tests.
//!
//! The blind spot this file closes: two review rounds found documentation stating things the code
//! did not do (`--fail-on-incomplete` documented as exit 2 while returning 1; a reporter list
//! naming two of four). A human reviewer catches that class of bug by reading prose and code side
//! by side; a test suite reads neither, unless something makes the prose itself an assertion.
//!
//! The output contracts **parse documentation at runtime** (`include_str!`, never a hand-copied
//! table) and drives either the real `vitest-dedup` binary or the library's public reporters
//! against what it parsed. Two consequences follow from that design, on purpose:
//!
//! - If a table is reformatted so the parser can no longer find it, [`parse_table`] panics naming
//!   what it expected, rather than silently returning nothing and passing. A parser that returns
//!   `vec![]` on a reformat would make the failure mode this file exists to close reappear as
//!   quietly as the drift itself.
//! - If documentation and behaviour actually disagree, the relevant test fails. That is the
//!   intended outcome, not a reason to weaken the assertion.
//!
//! The deficiency marker checks are prose lints, not proofs that a limitation is true. Hazard
//! claims also name owned recall cases, whose behavior is checked by the corpus gate.

use assert_cmd::Command;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use vitest_dedup::cli::ParsedArgs;
use vitest_dedup::config;
use vitest_dedup::model::{
    AnalysisResult, Finding, IncompleteCauses, Location, ModeSummary, Position, Rule, Severity,
    Span,
};
use vitest_dedup::reporters::{JsonReporter, Reporter};

#[path = "support/git.rs"]
mod fixture_git;
#[path = "support/report.rs"]
mod report;

const README: &str = include_str!("../README.md");
const RULES: &str = include_str!("../docs/rules.md");
/// The shipped Agent Skill. It is a *third* place the remedy is written down, and the one an
/// agent actually acts on -- the S10 sweep updated the message, `full_description` and the README
/// and left this stale, which is the sibling-site defect the sweep itself was about.
const AGENT_SKILL: &str = include_str!("../skills/vitest-dedup/SKILL.md");
const REPORTS_DOC: &str = include_str!("../docs/reports.md");
const INCOMPLETE_RUNS_DOC: &str = include_str!("../docs/incomplete-runs.md");
const JSON_REPORTER_SOURCE: &str = include_str!("../src/reporters/json.rs");
const VITEST_SURFACE_HAZARDS: &str = include_str!("../docs/vitest-surface/hazards.md");
const RECALL_MANIFEST: &str = include_str!("../fixtures/recall/manifest.json");

// ---------------------------------------------------------------------------------------------
// Generic markdown-table parsing. Shared by every table-backed contract below so there is exactly
// one place that knows what a GFM table looks like, instead of one hand-rolled parser per table.
// ---------------------------------------------------------------------------------------------

/// Splits one markdown source line into its table cells, or `None` if the line is not a table
/// row at all (does not start with `|` once trimmed).
fn split_row(line: &str) -> Option<Vec<String>> {
    let trimmed = line.trim();
    if !trimmed.starts_with('|') {
        return None;
    }
    let inner = trimmed.trim_start_matches('|').trim_end_matches('|');
    Some(inner.split('|').map(str::to_owned).collect())
}

/// A GFM header-separator row (`| --- | ---: | :--- |`): every cell contains only `-`, `:`, and
/// whitespace, and at least one dash.
fn is_separator_row(line: &str) -> bool {
    match split_row(line) {
        Some(cells) if !cells.is_empty() => cells.iter().all(|cell| {
            let trimmed = cell.trim();
            !trimmed.is_empty() && trimmed.chars().all(|ch| matches!(ch, '-' | ':'))
        }),
        _ => false,
    }
}

/// Strips the markdown formatting a table cell is likely to carry (code spans, emphasis) and
/// surrounding whitespace, so a parsed cell reads the same whether or not the author wrapped it
/// in backticks.
fn clean_cell(cell: &str) -> String {
    cell.replace(['`', '*'], "").trim().to_owned()
}

/// Finds the first markdown table in `markdown` whose header row's cells equal `header`
/// (case-insensitively, after [`clean_cell`]), and returns its body rows, each cell cleaned.
///
/// Panics -- naming the header it was looking for and the document it searched -- if no such
/// table is found, or if it is found but has zero body rows. This is the mechanism that makes a
/// reformatted table a loud test failure instead of a silently-empty, passing one.
fn parse_table(markdown: &str, header: &[&str], doc_name: &str) -> Vec<Vec<String>> {
    let lines: Vec<&str> = markdown.lines().collect();
    for (i, line) in lines.iter().enumerate() {
        let Some(cells) = split_row(line) else {
            continue;
        };
        let cleaned: Vec<String> = cells.iter().map(|c| clean_cell(c)).collect();
        if cleaned.len() != header.len() {
            continue;
        }
        let is_match = cleaned
            .iter()
            .zip(header)
            .all(|(cell, expected)| cell.eq_ignore_ascii_case(expected));
        if !is_match {
            continue;
        }
        let Some(separator) = lines.get(i + 1) else {
            continue;
        };
        if !is_separator_row(separator) {
            continue;
        }
        let mut rows = Vec::new();
        let mut j = i + 2;
        while let Some(row) = lines.get(j).and_then(|l| split_row(l)) {
            rows.push(row.iter().map(|c| clean_cell(c)).collect());
            j += 1;
        }
        assert!(
            !rows.is_empty(),
            "found the {header:?} table header in {doc_name} but it has no body rows -- \
             a table with a header and no rows almost certainly means the parser stopped in \
             the wrong place, not that the table is genuinely empty"
        );
        return rows;
    }
    panic!(
        "could not find a markdown table with header {header:?} in {doc_name}. Either the table \
         was reformatted in a way this parser does not recognize -- fix parse_table in \
         tests/docs_contract.rs -- or the table itself was removed, in which case the contract it \
         pinned needs a maintainer decision, not a silent pass."
    );
}

#[path = "docs_contract/fixtures.rs"]
mod fixtures;
use fixtures::*;

/// Parse numeric exit codes and meanings from the README contract table.
fn exit_code_table() -> Vec<(i32, String)> {
    parse_table(README, &["Code", "Meaning"], "README.md")
        .into_iter()
        .map(|row| {
            let code: i32 = row[0].trim().parse().unwrap_or_else(|_| {
                panic!("README's exit-code table has a non-numeric code in row {row:?}")
            });
            (code, row[1].clone())
        })
        .collect()
}

/// Looks up the documented meaning for `code`, failing loudly (naming the missing code) if the
/// table no longer documents it -- a code silently dropped from the table is exactly as much a
/// contract violation as one whose behaviour changed.
fn documented_meaning(codes: &[(i32, String)], code: i32) -> String {
    codes
        .iter()
        .find(|(c, _)| *c == code)
        .unwrap_or_else(|| panic!("README's exit-code table does not document exit code {code}"))
        .1
        .clone()
}

// =================================================================================================
// Contract 2: the reporter table in docs/reports.md.
//
// Pinned because the motivating review findings include a reporter list naming two of four --
// exactly the shape of bug "each output path was tested in isolation" (section 5c) also produces:
// nobody re-checks the whole table once one reporter changes.
// =================================================================================================

/// Parse reporter names/destinations from the public report documentation table.
fn reporter_table() -> Vec<(String, String)> {
    parse_table(
        REPORTS_DOC,
        &["Reporter", "Destination", "Best for"],
        "docs/reports.md",
    )
    .into_iter()
    .map(|row| (row[0].clone(), row[1].clone()))
    .collect()
}

// ================================================================================================
// Contract 3: the rule table in docs/rules.md.
//
// Each documented default must equal the rule's real default, and the rule set must equal Rule::ALL.
// ================================================================================================

/// Rows of the docs/rules.md rule table as (rule, default, meaning) strings.
fn rule_table() -> Vec<(String, String, String)> {
    parse_table(RULES, &["Rule", "Default", "Meaning"], "docs/rules.md")
        .into_iter()
        .map(|row| (row[0].clone(), row[1].clone(), row[2].clone()))
        .collect()
}

// =================================================================================================
// Contract 4: the JSON schema field list in src/reporters/json.rs's doc comment.
//
// Pinned because the doc comment's worked example previously omitted `inert` even though it is
// always serialized -- a documented example that omits a field a consumer depends on. Checked at
// every nesting level the example shows (report, finding, location), not only the top level,
// because that historical omission was at the finding level, not the top level.
// =================================================================================================

/// Extracts the first fenced ` ```json ` block from a `//!` doc comment in `source`, stripping the
/// comment prefix from each line so the result parses as bare JSON.
fn extract_doc_json_example(source: &str, doc_name: &str) -> serde_json::Value {
    let mut in_block = false;
    let mut buffer = String::new();
    for line in source.lines() {
        let Some(content) = line.trim_start().strip_prefix("//!") else {
            if in_block {
                break; // Left the doc comment mid-block: malformed, stop rather than guess.
            }
            continue;
        };
        let content = content.strip_prefix(' ').unwrap_or(content);
        if content.trim() == "```json" {
            in_block = true;
            continue;
        }
        if in_block && content.trim() == "```" {
            return serde_json::from_str(&buffer).unwrap_or_else(|error| {
                panic!(
                    "found a ```json block in {doc_name}'s doc comment, but it does not parse \
                     as JSON: {error}\n---\n{buffer}"
                )
            });
        }
        if in_block {
            buffer.push_str(content);
            buffer.push('\n');
        }
    }
    panic!(
        "could not find a fenced ```json code block in {doc_name}'s doc comment; if the schema \
         example was reformatted or removed, this contract can no longer verify the field list \
         it is meant to pin"
    );
}

/// Return sorted JSON object keys, panicking with context when the value is not an object.
fn sorted_object_keys(value: &serde_json::Value, what: &str) -> Vec<String> {
    let mut keys: Vec<String> = value
        .as_object()
        .unwrap_or_else(|| panic!("expected {what} to be a JSON object, got {value}"))
        .keys()
        .cloned()
        .collect();
    keys.sort_unstable();
    keys
}

/// Build a representative analysis result for public report-schema assertions.
fn sample_analysis_result() -> AnalysisResult {
    let location = |path: &str, line: u32, column: u32| Location {
        path: PathBuf::from(path),
        span: Span {
            start: Position { line, column },
            end: Position {
                line,
                column: column + 5,
            },
            start_byte: 0,
            end_byte: 5,
        },
    };
    AnalysisResult {
        findings: vec![Finding {
            registration_files: Vec::new(),
            rule: Rule::DuplicateTest,
            severity: Severity::Error,
            message: "identical bodies under an equivalent context".to_owned(),
            locations: vec![
                location("src/a.test.ts", 10, 3),
                location("src/b.test.ts", 20, 5),
            ],
            titles: vec!["suite > a".to_owned(), "suite > b".to_owned()],
            inert: vec![false, false],
            baselined: false,
            covers: None,
            cases: Vec::new(),
        }],
        tests_analyzed: 4,
        eligible_cases: 4,
        files_analyzed: 2,
        incomplete_causes: IncompleteCauses::default(),
        had_error_finding: true,
        error_cases: 0,
        unresolved_tests: 0,
        blind_files: Vec::new(),
        excluded_files: Vec::new(),
        exclusions: Default::default(),
        modes: ModeSummary::default(),
    }
}

#[path = "docs_contract/deficiency_lint.rs"]
mod deficiency_lint;
#[path = "docs_contract/page_titles.rs"]
mod page_titles;
#[path = "docs_contract/quality_exits.rs"]
mod quality_exits;
#[path = "docs_contract/remedies.rs"]
mod remedies;
#[path = "docs_contract/report_schema.rs"]
mod report_schema;
#[path = "docs_contract/reporter_modes.rs"]
mod reporter_modes;
#[path = "docs_contract/rule_tables.rs"]
mod rule_tables;
