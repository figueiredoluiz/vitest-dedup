import assert from "node:assert/strict";
import test from "node:test";
import { checkFence, docLines, inspect, segment } from "./check-doc-accuracy.mjs";
import { onlyProblem, problemsFor } from "../../npm/test/support/doc-accuracy.mjs";

test("a content line starting with a fence marker does not close the block", () => {
  // FENCE's info-string group is `[^\s`]*`, which matches EMPTY against a marker followed by a
  // backtick -- so this line closed the block and `{oops` was never validated.
  const source = [
    "```json",
    '{"a": 1}',
    "``` `inline` in prose",
    "{oops not json",
    "```",
  ].join("\n");
  const { fences } = segment("probe.md", source);
  assert.equal(fences.length, 1, "the block is one fence, not two");
  assert.equal(
    checkFence(fences[0]).length,
    1,
    "and its malformed content is reported rather than skipped",
  );
});

test("a block-form Rust doc comment is scanned like a line-form one", () => {
  // `/** */` and `/*! */` projected to null, so every fence and claim inside one was invisible.
  // No block comment exists in the tree today, which is why this had to close before one does.
  const source = [
    "/** Doc block.",
    " *",
    " * ```json",
    " * {bad json here}",
    " * ```",
    " */",
    "pub fn f() {}",
    "/*! One-liner: 2,048 bytes is 2 KiB. */",
  ].join("\n");
  const projected = docLines("x.rs", source);
  assert.ok(
    projected.includes("```json"),
    `a fence inside a block comment must be projected: ${JSON.stringify(projected)}`,
  );
  assert.ok(
    projected.some((line) => line?.includes("2,048 bytes is 2 KiB")),
    "a one-line block comment is projected too",
  );
  const { fences } = segment("x.rs", source);
  assert.equal(
    fences.flatMap(checkFence).length,
    1,
    "and its malformed JSON is reported",
  );
});

// ---------------------------------------------------------------------------------------------
// Second review round on PR #13.
// ---------------------------------------------------------------------------------------------

test("a backtick inside a backtick-fence info string does not open a fence", () => {
  // CommonMark forbids it precisely so inline code is not mistaken for an opener. Treating it as
  // one swallowed the prose after it and reported "block is never closed" -- a FALSE failure,
  // which is the one outcome this gate must never produce.
  const { fences } = segment(
    "p.md",
    ["```json`text`", "", "Ordinary prose, not JSON."].join("\n"),
  );
  assert.equal(fences.length, 0, "inline code is not a fence");

  // The rule is marker-specific: a tilde fence has no such restriction.
  const tilde = segment("p.md", ["~~~json`x`", '{"a": 1}', "~~~"].join("\n"));
  assert.equal(
    tilde.fences.length,
    1,
    "a tilde fence may carry a backtick in its info string",
  );

  // And an ordinary fence is unaffected.
  const plain = segment("p.md", ["```json", '{"a": 1}', "```"].join("\n"));
  assert.equal(plain.fences.length, 1);
  assert.equal(checkFence(plain.fences[0]).length, 0);
});

test("a Rust block comment is tracked by nesting depth, not by the first close", () => {
  // Rust block comments nest. An inner `*/` used to end the outer doc comment, after which the
  // rest projected to null and its fences were skipped entirely.
  const nested = docLines(
    "x.rs",
    [
      "/** Doc.",
      " * /* inner */",
      " * ```json",
      " * {bad}",
      " * ```",
      " */",
    ].join("\n"),
  );
  assert.ok(
    nested.includes("```json"),
    `the fence after a nested comment must survive: ${JSON.stringify(nested)}`,
  );

  // And a comment can close part-way through a line, with code after it. Anchoring on `*/$` left
  // the scanner believing it was still inside, so real Rust downstream was read as prose.
  const midLine = docLines(
    "y.rs",
    ["/** Doc. */ pub fn f() {}", 'let s = "```json";'].join("\n"),
  );
  assert.equal(
    midLine[1],
    null,
    `code after a closed comment is not documentation: ${midLine}`,
  );

  // An ordinary (non-doc) block comment is not documentation either, at any depth.
  const ordinary = docLines(
    "z.rs",
    ["/* plain /* nested */ still plain */", "/// real doc"].join("\n"),
  );
  assert.deepEqual(ordinary, [null, "real doc"]);
});

test("a doc marker inside a Rust string literal is not documentation", () => {
  // The blocking defect. Rust raw strings hold anything, so this is valid source -- and read
  // without lexical context its `///` lines projected as documentation, the fence opened, `{bad}`
  // failed to parse, and the gate rejected a correct file. A gate that fails valid source gets
  // switched off; one that misses a defect only misses a defect.
  //
  // Not introduced by the block-comment scanner: the original line-form-only regex matched `///`
  // inside a raw string in exactly the same way.
  const blocking = [
    'const EXAMPLE: &str = r#"',
    "/// ```json",
    "/// {bad}",
    "/// ```",
    '"#;',
  ];
  const { fences } = segment("x.rs", blocking.join("\n"));
  assert.equal(fences.length, 0, "a fence inside a raw string is not a fence");
  assert.deepEqual(docLines("x.rs", blocking.join("\n")), [
    null,
    null,
    null,
    null,
    null,
  ]);

  // Every string form that can hide one, and the real doc comment after each, which must survive.
  const cases = [
    ["raw", ['let a = r#"', "/// fake", '"#;', "/// real"]],
    ["raw, many hashes", ['let a = r###"', "/// fake", '"###;', "//! real"]],
    ["normal, spanning lines", ['let a = "', "/// fake", '";', "/// real"]],
    ["escaped quote", ['let a = "x\\" /// fake";', "/// real"]],
    ["byte string", ['let a = br#"', "/// fake", '"#;', "/// real"]],
    [
      "block-comment opener in a string",
      ['let a = "/* not a comment";', "/// real"],
    ],
  ];
  for (const [name, lines] of cases) {
    assert.deepEqual(
      docLines("x.rs", lines.join("\n")).filter((line) => line !== null),
      ["real"],
      `${name}: only the real doc comment is documentation`,
    );
  }

  // A lifetime is not a char literal, and mistaking one for an unterminated literal would
  // swallow the rest of the file.
  assert.deepEqual(
    docLines("x.rs", ["fn f<'a>(x: &'a str) {}", "/// real"].join("\n")).filter(
      Boolean,
    ),
    ["real"],
  );
});
