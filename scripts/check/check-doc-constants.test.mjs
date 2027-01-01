import assert from "node:assert/strict";
import test from "node:test";
import { FLOORS, adjudicate, adjudicateAgainstConstant, candidateBytes, claimsIn, constantUnitTies, evaluateByteExpression, inspect, workPerformedProblems } from "./check-doc-accuracy.mjs";

// ---------------------------------------------------------------------------------------------
// Check 2b -- a byte constant's doc comment is tied to the constant itself.
//
// The failure this exists for is drift: the doc comment and the literal beneath it are the same
// fact written twice, and nothing made them agree. So the test that matters is the one where they
// disagree, and it is written first.
// ---------------------------------------------------------------------------------------------

test("a doc comment that disagrees with its own byte constant fails", () => {
  const source = [
    "/// Per-file size limit before a discovered file is skipped.",
    "///",
    "/// 8 MiB comfortably covers even large generated test files.",
    "pub const MAX_SOURCE_FILE_BYTES: u64 = 4 * 1024 * 1024;",
  ].join("\n");

  const ties = constantUnitTies("src/discovery.rs", source);
  assert.equal(ties.length, 1, "the constant and its comment are one tie");
  const result = adjudicateAgainstConstant(ties[0]);
  assert.equal(
    result.verdict,
    "mismatch",
    "halving the constant without touching the sentence above it is the drift this catches",
  );
  assert.match(result.message, /MAX_SOURCE_FILE_BYTES/);
  assert.match(result.message, /4,194,304 bytes is 4 MiB/);

  // And it reaches the gate's problem list, not just the adjudicator.
  const { problems } = inspect([{ path: "src/discovery.rs", source }]);
  assert.equal(problems.length, 1, `${JSON.stringify(problems)}`);
  assert.match(problems[0], /^src\/discovery\.rs:3: /, "the failure quotes the sentence, not the declaration");
});

test("a mismatch FAILS rather than skipping -- the difference from check 2", () => {
  // Check 2 skips when no candidate reproduces the claim, because it cannot tell an unassociated
  // figure from a wrong one. Here the declaration establishes the association, so silence would
  // be a check that can never fail. This test is what stops a future simplification from
  // "fixing" the noise by returning `skipped`.
  const wrong = [
    "/// 1 MiB is the ceiling.",
    "const MAX_THING_BYTES: usize = 8 * 1024 * 1024;",
  ].join("\n");
  assert.equal(adjudicateAgainstConstant(constantUnitTies("x.rs", wrong)[0]).verdict, "mismatch");

  // The same figures through check 2's adjudicator: no byte figure is written in the prose, so
  // there is nothing to associate and it stays quiet. Both behaviours are correct for their own
  // mechanism, which is why 2b is a separate one.
  const claim = claimsIn("1 MiB is the ceiling.")[0];
  assert.equal(adjudicate(claim, candidateBytes("1 MiB is the ceiling.")).verdict, "skipped");
});

test("a KB/KiB conflation against a constant is named as one", () => {
  // The figure has to be written precisely enough for the two bases to be distinguishable at all:
  // "8 MB" for 8,388,608 bytes is 8.39 decimally, and half an ulp at one significant figure is
  // 0.5, so it passes -- correctly, because that is what "I rounded this" means. The KB/KiB
  // defect only becomes *detectable* at the precision the original review caught it: the 3.39 /
  // 3.64 pair, where the bases are 7.4% apart and the claim is written to two decimals.
  const source = [
    "/// 3.39 GB of it.",
    "const MAX_THING_BYTES: usize = 3_642_000_000;",
  ].join("\n");
  const result = adjudicateAgainstConstant(constantUnitTies("x.rs", source)[0]);
  assert.equal(result.verdict, "wrong-base", result.message);
  assert.match(result.message, /write "3\.39 GiB"/);

  // The sibling of that same claim is the true one and must stay quiet.
  const right = [
    "/// 3.39 GiB of it.",
    "const MAX_THING_BYTES: usize = 3_642_000_000;",
  ].join("\n");
  assert.equal(
    adjudicateAgainstConstant(constantUnitTies("x.rs", right)[0]).verdict,
    "ok",
  );
});

test("a doc comment naming several figures is left to the paragraph scanner", () => {
  // The measured case: `MAX_DEPTH_STACK_BUDGET_BYTES` documents a 2 MiB libtest stack, then says
  // the constant is *half* of it. Tying every figure in that comment to the constant reports
  // correct prose as wrong, which is how a gate gets switched off.
  const source = [
    "/// Derived from the 2 MiB a `libtest` thread gets by default -- halved, so the recursion",
    "/// may occupy at most half of it, leaving ~183 KiB of room.",
    "#[cfg(test)]",
    "const MAX_DEPTH_STACK_BUDGET_BYTES: usize = 1024 * 1024;",
  ].join("\n");
  assert.deepEqual(constantUnitTies("x.rs", source), [], "two figures, so no tie is claimed");

  // One figure and the same attribute line: the attribute must not break the association.
  const single = [
    "/// 1 MiB of stack.",
    "#[cfg(test)]",
    "const MAX_DEPTH_STACK_BUDGET_BYTES: usize = 1024 * 1024;",
  ].join("\n");
  assert.equal(constantUnitTies("x.rs", single).length, 1, "an attribute between the two is not a gap");
});

test("only `*_BYTES` constants are admitted, and only literal arithmetic", () => {
  const notBytes = ["/// 4 KB of them.", "const MAX_PROJECTS: usize = 256;"].join("\n");
  assert.deepEqual(constantUnitTies("x.rs", notBytes), [], "256 projects is not 4 KB of anything");

  const notLiteral = [
    "/// 8 MiB.",
    "const MAX_THING_BYTES: usize = OTHER_LIMIT * 2;",
  ].join("\n");
  assert.deepEqual(constantUnitTies("x.rs", notLiteral), [], "a reference is not a figure this can read");

  assert.equal(evaluateByteExpression("8 * 1024 * 1024"), 8_388_608);
  assert.equal(evaluateByteExpression("2_000"), 2000);
  assert.equal(evaluateByteExpression("(4 + 1) * 1024"), 5120);
  // A shift is real Rust and is NOT read: accepting only what the parser proves it understands is
  // why a wrong value can never be invented here.
  assert.equal(evaluateByteExpression("1 << 20"), null);
  assert.equal(evaluateByteExpression("compute()"), null);
  assert.equal(evaluateByteExpression("0"), null);
  assert.equal(evaluateByteExpression(""), null);
  assert.equal(evaluateByteExpression(undefined), null);
});

test("markdown is never scanned for constants", () => {
  const source = ["/// 8 MiB.", "const MAX_THING_BYTES: usize = 4 * 1024 * 1024;"].join("\n");
  assert.deepEqual(constantUnitTies("README.md", source), [], "a .md file holds prose, not declarations");
});

test("a tied claim is not also counted as skipped", () => {
  // Reporting one sentence as both "checked against a constant" and "skipped for want of a byte
  // figure" would overstate the gate's coverage in the direction that flatters it.
  const source = [
    "/// Per-file size limit.",
    "///",
    "/// 8 MiB covers it.",
    "pub const MAX_SOURCE_FILE_BYTES: u64 = 8 * 1024 * 1024;",
  ].join("\n");
  const { stats, skipped, checked, problems } = inspect([{ path: "src/discovery.rs", source }]);
  assert.deepEqual(problems, []);
  assert.equal(stats.constantClaims, 1);
  assert.equal(stats.unitClaims, 0, "the tied claim left the paragraph scanner's denominator");
  assert.deepEqual(skipped, []);
  assert.equal(checked.length, 1);
  assert.match(checked[0], /MAX_SOURCE_FILE_BYTES = 8,388,608 bytes/);
});

test("the constant floor fails when the tie count falls", () => {
  // The silent-weakening path: the admission rule is "exactly one unit figure", so adding a
  // second sentence to a tied comment drops it out of the check and leaves a green run behind.
  // The floor is what turns that into a failure.
  const stats = Object.fromEntries(Object.entries(FLOORS));
  const problems = workPerformedProblems({
    ...stats,
    constantClaims: FLOORS.constantClaims - 1,
  });
  assert.equal(problems.length, 1);
  assert.match(problems[0], new RegExp(`constantClaims = ${FLOORS.constantClaims - 1}, below the floor of ${FLOORS.constantClaims}`));

  // Absent, not merely low: `undefined < 3` is false, which is how a floor passes on a field
  // nobody reported.
  const absent = workPerformedProblems({
    ...stats,
    constantClaims: undefined,
  });
  assert.equal(absent.length, 1);
  assert.match(absent[0], /constantClaims is undefined, not a non-negative integer/);
});

test("every floor is checked for type before it is compared", () => {
  for (const name of Object.keys(FLOORS)) {
    const stats = Object.fromEntries(
      Object.entries(FLOORS).map(([key, value]) => [key, value + 1]),
    );
    delete stats[name];
    const problems = workPerformedProblems(stats);
    assert.equal(problems.length, 1);
    assert.match(
      problems[0],
      new RegExp(`${name} is undefined, not a non-negative integer`),
    );
  }
});
