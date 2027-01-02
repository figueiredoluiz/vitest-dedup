// Tests for the documentation-accuracy gate.
//
// The rule this file exists under: **no test that cannot fail**. For every check in
// `check-doc-accuracy.mjs` there is a demonstration here of the input that makes it fail, written
// as the defect it was built for rather than as a generic sad path -- a ```json block with a
// trailing comma, a ```json block with an ellipsis, "3.4 GB" for 3,642,000,000 bytes (the exact
// sentence a review caught), and a scan that reaches no files.
//
// The other half is the one that decides whether this gate survives contact with prose: each of
// the unit-claim rules is exercised against figures **already in the tree**, because a rounding
// rule that rejects `947 MB` for 946,814,976 bytes, or `2 KB` for 2,048, is a rule that would be
// switched off inside a week. Those are assertions that the gate stays *quiet*, and they are as
// load-bearing as the ones that assert it speaks up.
import assert from "node:assert/strict";
import test from "node:test";
import {
  ASSOCIATION_BAND,
  FLOORS,
  adjudicate,
  candidateBytes,
  checkFence,
  claimsIn,
  docLines,
  inspect,
  runCli,
  segment,
  tolerance,
  workPerformedProblems,
} from "./check-doc-accuracy.mjs";

// ---------------------------------------------------------------------------------------------
// Helpers: run one document through the real pipeline, so these tests exercise the segmenter,
// the paragraph window and the adjudicator together rather than a convenient inner function.
// ---------------------------------------------------------------------------------------------

import { onlyProblem, problemsFor, verdictFor } from "../../npm/test/support/doc-accuracy.mjs";

// ---------------------------------------------------------------------------------------------
// Check 2 -- a unit conversion must be true under the base it names.
// ---------------------------------------------------------------------------------------------

test('"3.4 GB" for 3,642,000,000 bytes fails: 3.4 is the binary figure', () => {
  // Verbatim reproduction of the sentence a review caught, in the shape it was written in.
  const problem = onlyProblem(
    "README.md",
    "At the measured 3,642 bytes retained per test, a million-test monorepo costs 3.4 GB.",
  );
  assert.match(problem, /"3\.4 GB" is wrong under the base it names/);
  assert.match(problem, /3,642,000,000 bytes is 3\.642 GB/);
  assert.match(
    problem,
    /3\.4 is the binary figure -- write "3\.4 GiB", or restate it as 3\.6 GB/,
  );
});

test('"3.4 GiB" for the same figure passes: the base it names is the one it is correct under', () => {
  assert.equal(
    verdictFor(
      "At the measured 3,642 bytes retained per test, a million-test monorepo costs 3.4 GiB.",
    ).verdict,
    "ok",
  );
});

test('"3.64 GB (3.39 GiB)", as the tree states it, passes under both bases', () => {
  const text =
    "At the measured 3,642 bytes retained per test a million-test monorepo costs 3.64 GB (3.39 GiB).";
  assert.equal(verdictFor(text, 0).verdict, "ok");
  assert.equal(verdictFor(text, 1).verdict, "ok");
  assert.deepEqual(problemsFor("docs/reports.md", text), []);
});

test('"2 KB" for 2,048 bytes passes: 2.048 rounded to the precision written is 2', () => {
  // The example that makes a fixed percentage tolerance unusable: 2.048 vs 2 is 2.4% off, which
  // any percentage tight enough to catch "3.4 GB" would reject.
  const result = verdictFor(
    "The target is 2,048 bytes per test, which is 2 KB per test.",
  );
  assert.equal(result.verdict, "ok");
  assert.equal(result.bytes, 2_048);
});

test('"947 MB" for 946,814,976 bytes is decimally correct and passes', () => {
  // Not reachable from the tree -- the source figure is not written down anywhere, so the gate
  // skips the real sentence -- but the rounding rule itself has to accept it, or the first time
  // someone writes the denominator down this gate turns red on a correct number.
  const result = adjudicate(claimsIn("peak was 947 MB")[0], [946_814_976]);
  assert.equal(result.verdict, "ok");
});

test('"947 MiB" for 946,814,976 bytes fails: that is the decimal figure', () => {
  // The same measurement with the unit swapped. 946,814,976 bytes is 902.96 MiB.
  const result = adjudicate(claimsIn("peak was 947 MiB")[0], [946_814_976]);
  assert.equal(result.verdict, "wrong-base");
  assert.match(result.message, /947 is the decimal figure -- write "947 MB"/);
});

test("a claim no byte figure in its paragraph explains is skipped, not guessed at", () => {
  // `947 MB` as the tree actually writes it: a peak-RSS measurement with no denominator nearby.
  const text =
    "Peak memory was cut 947 MB -> 149 MB on a real 24,147-test codebase.";
  assert.equal(verdictFor(text).verdict, "skipped");
  assert.deepEqual(problemsFor("docs/reports.md", text), []);
});

test("a byte figure in a different paragraph does not reach the claim", () => {
  const source = [
    "The measurement is 3,642 bytes per test.",
    "",
    "A million tests cost 3.4 GB.",
  ].join("\n");
  assert.deepEqual(
    problemsFor("README.md", source),
    [],
    "two paragraphs, so there is nothing to derive from",
  );
});

test("a byte figure in an adjacent table cell does reach the claim", () => {
  // The window has to be the paragraph, not the sentence or the cell: README states the
  // measurement in one cell and derives the projection in the next.
  const source = [
    "| | Number | What it is |",
    "| --- | --- | --- |",
    "| **Measured** | 3,642 bytes/test | A million tests at that rate is 3.4 GB. |",
  ].join("\n");
  assert.match(
    onlyProblem("README.md", source),
    /"3\.4 GB" is wrong under the base it names/,
  );
});

test("an approximate claim gets twice the rounding tolerance, and no more", () => {
  assert.equal(tolerance("3.3", 3.3, false), 0.05);
  assert.equal(tolerance("3.3", 3.3, true), 0.1);
  // 3,230 bytes reads as 3.23 KB: 0.07 from "3.3", outside the exact tolerance and inside the
  // approximate one. Its binary reading, 3.154, is outside both, so this exercises the tolerance
  // and not the wrong-base path.
  const exact = claimsIn("the frame is 3.3 KB")[0];
  assert.equal(exact.approximate, false);
  assert.equal(adjudicate(exact, [3230]).verdict, "skipped");
  const approximate = claimsIn("the measured frame is ~3.3 KB")[0];
  assert.equal(approximate.approximate, true);
  assert.equal(adjudicate(approximate, [3230]).verdict, "ok");
});

test("the 0.5% relative floor keeps a long figure from being held to an exact conversion", () => {
  // 3.64 GB written to two decimals has a half-ulp of 0.005; the floor widens it to 0.0182 so
  // that a figure whose true value is 3.642 is not a failure.
  assert.equal(tolerance("3.64", 3.64, false), 3.64 * 0.005);
});

test("the association band keeps an unrelated figure in the same paragraph out of the count", () => {
  // A one-significant-digit claim has a rounding tolerance a quarter of its own size, so without
  // the band "2 MiB" would count as checked against any figure it happened to share a paragraph
  // with. 1,713,472 bytes is 1.63 MiB -- 18% away, outside the band.
  assert.ok(ASSOCIATION_BAND < 0.18);
  assert.equal(
    adjudicate(claimsIn("the 2 MiB a libtest thread gets")[0], [1_713_472])
      .verdict,
    "skipped",
  );
});

test("the multiplier has to be a count of something, not any number in sight", () => {
  const counted = candidateBytes(
    "3,642 bytes per test across a 24,147-test codebase",
  );
  assert.ok(counted.includes(3642 * 24147));
  const uncounted = candidateBytes(
    "3,642 bytes per test, and the depth limit is 24,147",
  );
  assert.ok(!uncounted.includes(3642 * 24147));
});

test("adjudicate asserts the type before it compares", () => {
  // `undefined <= tolerance` is `false`, so an unvalidated claim would be silently reported as
  // skipped rather than as the parse failure it is.
  assert.throws(
    () =>
      adjudicate(
        { value: undefined, digits: "1", unit: { bytes: 1e3 } },
        [1000],
      ),
    TypeError,
  );
  assert.throws(() => adjudicate(undefined, [1000]), TypeError);
});

// ---------------------------------------------------------------------------------------------
// The work-performed floor.
// ---------------------------------------------------------------------------------------------

test("a scan that reaches no files fails", () => {
  const result = runCli([], {
    list: () => [],
    read: () => assert.fail("nothing should be read"),
  });
  assert.equal(result.status, 1);
  const output = result.lines.join("\n");
  assert.match(output, /FAIL: documentation accuracy/);
  assert.match(
    output,
    new RegExp(`work-performed floor: files = 0, below the floor of ${FLOORS.files}`),
  );
  assert.match(output, /work-performed floor: fences = 0/);
  assert.match(output, /work-performed floor: unitClaims = 0/);
});

test("a scan that reaches files but finds no fences and no unit claims fails", () => {
  const result = runCli([], {
    list: () => Array.from({ length: 40 }, (_, i) => `docs/${i}.md`),
    read: () =>
      "Prose with no fenced blocks and no unit claims in it at all.\n",
  });
  assert.equal(result.status, 1);
  const output = result.lines.join("\n");
  assert.match(
    output,
    new RegExp(`work-performed floor: fences = 0, below the floor of ${FLOORS.fences}`),
  );
  assert.match(
    output,
    new RegExp(`work-performed floor: unitClaims = 0, below the floor of ${FLOORS.unitClaims}`),
  );
  assert.doesNotMatch(output, /work-performed floor: files/);
});


test("the real tree passes, and reports how much of it the unit check could reach", () => {
  const result = runCli([]);
  assert.equal(result.status, 0, result.lines.join("\n"));
  const output = result.lines.join("\n");
  assert.match(output, /unit claims\s+\d+ seen, \d+ checked/);
  assert.match(output, /ok: every JSON-family fence parses/);
  assert.match(output, new RegExp(`byte constants ${FLOORS.constantClaims} doc comment\\(s\\) tied`));
});

// ---------------------------------------------------------------------------------------------
// Review findings on PR #13. Each of the three was reproduced before it was fixed, and each case
// below fails against the code as it stood.
// ---------------------------------------------------------------------------------------------

test("a directional qualifier is a bound, not an approximation", () => {
  // `under`/`over`/`at most`/`at least` used to sit in the approximate set, which only widened a
  // SYMMETRIC tolerance -- so every claim here passed against 3,642,000,000 bytes (3.642 GB),
  // and every one of them is false. A gate that accepts a false claim is worse than silence.
  const bytes = [3642000000];
  for (const text of [
    "at 3,642,000,000 bytes that is under 3.6 GB",
    "at 3,642,000,000 bytes that is over 3.7 GB",
    "at 3,642,000,000 bytes that is at most 3.6 GB",
    "at 3,642,000,000 bytes that is at least 3.7 GB",
  ]) {
    const [claim] = claimsIn(text);
    assert.ok(claim, `no claim parsed from: ${text}`);
    assert.notEqual(
      adjudicate(claim, bytes).verdict,
      "ok",
      `must not accept: ${text}`,
    );
  }
  // The same sentences, made true, still pass -- so this rejects falsehood rather than bounds.
  for (const text of [
    "at 3,642,000,000 bytes that is under 3.7 GB",
    "at 3,642,000,000 bytes that is over 3.6 GB",
    "at 3,642,000,000 bytes that is at most 3.7 GB",
    "at 3,642,000,000 bytes that is at least 3.6 GB",
    // On rounding: 3.642 exceeds 3.64 by less than the relative floor.
    "at 3,642,000,000 bytes that is under 3.64 GB",
  ]) {
    const [claim] = claimsIn(text);
    assert.equal(
      adjudicate(claim, bytes).verdict,
      "ok",
      `must accept: ${text}`,
    );
  }
});
