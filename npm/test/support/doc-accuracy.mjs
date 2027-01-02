import assert from "node:assert/strict";
import { adjudicate, candidateBytes, claimsIn, inspect } from "../../../scripts/check/check-doc-accuracy.mjs";

/**
 * Inspect one supplied documentation file and return all accuracy problems reported for it.
 */
export function problemsFor(path, source) {
  return inspect([{ path, source }]).problems;
}

/**
 * Inspect a supplied file, assert exactly one documentation problem, and return that problem.
 */
export function onlyProblem(path, source) {
  const problems = problemsFor(path, source);
  assert.equal(
    problems.length,
    1,
    `expected exactly one problem, got: ${JSON.stringify(problems, null, 2)}`,
  );
  return problems[0];
}

/** Adjudicates one claim in `text` -- the first one -- against that same text's byte figures. */
export function verdictFor(text, index = 0) {
  const claims = claimsIn(text);
  assert.ok(
    claims.length > index,
    `no claim #${index} found in ${JSON.stringify(text)}`,
  );
  return adjudicate(claims[index], candidateBytes(text));
}
