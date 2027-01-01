import assert from "node:assert/strict";
import test from "node:test";
import { checkFence, docLines, inspect, segment } from "./check-doc-accuracy.mjs";
import { onlyProblem, problemsFor } from "../../npm/test/support/doc-accuracy.mjs";

// ---------------------------------------------------------------------------------------------
// Check 1 -- a fence must be what it claims.
// ---------------------------------------------------------------------------------------------

test("a ```json fence with a trailing comma fails", () => {
  const problem = onlyProblem(
    "docs/example.md",
    [
      "# Report",
      "",
      "```json",
      "{",
      '  "schemaVersion": "0.1",',
      '  "findings": [],',
      "}",
      "```",
      "",
    ].join("\n"),
  );
  assert.match(
    problem,
    /^docs\/example\.md:3: ```json block does not parse as JSON/,
  );
});

test("a ```json fence with an ellipsis placeholder fails, and says it is a schematic", () => {
  // The defect verbatim: the `--debug-memory` record was published under a ```json label with
  // `…` standing in for the per-field breakdown, so pasting it into a parser failed.
  const problem = onlyProblem(
    "README.md",
    [
      "```json",
      '{"type":"memory","fields":{"body":…,"scalars":0}}',
      "```",
    ].join("\n"),
  );
  assert.match(problem, /```json block does not parse as JSON/);
  assert.match(problem, /bare `…`\/`\.\.\.` placeholders in value position/);
  assert.match(problem, /label the block ```text/);
});

test("an ASCII `...` placeholder fails the same way", () => {
  const problem = onlyProblem(
    "src/reporters/sarif.rs",
    [
      "//! ```json",
      '//! { "runs": [{ "tool": { "driver": { "rules": [ ... ] } } }] }',
      "//! ```",
    ].join("\n"),
  );
  assert.match(problem, /bare `…`\/`\.\.\.` placeholders in value position/);
});

test("a ```json fence carrying two records is named as a JSON Lines stream, not a JSON document", () => {
  const problem = onlyProblem(
    "docs/reports.md",
    [
      "```json",
      '{"type":"finding","rule":"duplicate-test"}',
      '{"type":"summary","errors":1}',
      "```",
    ].join("\n"),
  );
  assert.match(problem, /Each of its 2 lines parses on its own/);
  assert.match(problem, /label it ```jsonl/);
});

test("a ```jsonl fence fails on the one line that does not parse, naming that line", () => {
  const problem = onlyProblem(
    "src/reporters/jsonl.rs",
    [
      "//! ```jsonl",
      '//! {"type":"finding","rule":"duplicate-test"}',
      '//! {"type":"summary","errors":1,}',
      "//! ```",
    ].join("\n"),
  );
  assert.match(problem, /```jsonl line 3 does not parse as JSON/);
});

test("a valid ```json document and a valid ```jsonl stream both pass", () => {
  assert.deepEqual(
    problemsFor(
      "docs/ok.md",
      ["```json", '{"a": [1, 2], "b": null}', "```"].join("\n"),
    ),
    [],
  );
  assert.deepEqual(
    problemsFor(
      "docs/ok.md",
      ["```jsonl", '{"a":1}', "", '{"b":2}', "```"].join("\n"),
    ),
    [],
  );
});

test("an empty JSON-family fence fails rather than vacuously passing", () => {
  assert.match(
    onlyProblem("docs/ok.md", ["```json", "```"].join("\n")),
    /block is empty/,
  );
});

test("an unterminated JSON fence fails rather than swallowing the rest of the file", () => {
  const problem = onlyProblem("docs/ok.md", ["```json", '{"a": 1}'].join("\n"));
  assert.match(problem, /is never closed/);
});

test("fences in other languages are not parsed as JSON", () => {
  assert.deepEqual(
    problemsFor(
      "README.md",
      ["```sh", "vitest-dedup . --reporters json", "```"].join("\n"),
    ),
    [],
  );
  assert.deepEqual(
    problemsFor(
      "README.md",
      ["```text", '{"fields":{"body":…}}', "```"].join("\n"),
    ),
    [],
    "a schematic labelled ```text is prose and makes no machine-format promise",
  );
});

test("a fence indented inside a list item is still found and still checked", () => {
  // `docs/vitest-surface.md` writes fences three spaces in, under numbered list items.
  const problem = onlyProblem(
    "docs/vitest-surface.md",
    ["1. Example:", "", "   ```json", '   {"a": 1,}', "   ```", ""].join("\n"),
  );
  assert.match(problem, /```json block does not parse as JSON/);
});

test("Rust fences are read only inside doc comments, and code cannot continue one", () => {
  const source = [
    "//! ```json",
    '//! {"a": 1}',
    "//! ```",
    "fn f() {",
    '    let s = "```json";',
    '    let t = "{ not json";',
    "}",
    "",
  ].join("\n");
  const { fences } = segment("src/lib.rs", source);
  assert.equal(fences.length, 1);
  assert.equal(fences[0].language, "json");
  assert.deepEqual(problemsFor("src/lib.rs", source), []);
});
