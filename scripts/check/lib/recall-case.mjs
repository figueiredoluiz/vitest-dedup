import { ALL_RULES } from './fixture-directives.mjs'

/** Validate case identity before interpreting its work counts. */
export function validateCaseIdentity(testCase, names, failures) {
  const where = `case ${testCase.name ?? '<unnamed>'}`
  for (const field of ['name', 'path', 'rule', 'role']) {
    if (typeof testCase[field] !== 'string' || testCase[field] === '') {
      failures.push(`FAIL ${where}: \`${field}\` must be a non-empty string`)
    }
  }
  if (names.has(testCase.name)) failures.push(`FAIL ${where}: duplicate case name`)
  names.add(testCase.name)
  if (!ALL_RULES.has(testCase.rule)) {
    failures.push(`FAIL ${where}: unknown rule "${testCase.rule}"`)
  }
  if (!['positive', 'negative', 'variant'].includes(testCase.role)) {
    failures.push(`FAIL ${where}: role must be positive, negative, or variant`)
  }
  return where
}

/** Validate optional owned-engine compatibility counts before the common fields. */
function validateNextCounts(testCase, where, failures) {
  if (testCase.expectedIncompleteNext !== undefined && typeof testCase.expectedIncompleteNext !== 'boolean') {
    failures.push(
      `FAIL ${where}: \`expectedIncompleteNext\` must be a boolean -- the analyzer's ` +
        `completeness for the case, asserted by the recall judge`,
    )
  }
  if (
    testCase.expectedUnresolvedNext !== undefined &&
    (!Number.isInteger(testCase.expectedUnresolvedNext) || testCase.expectedUnresolvedNext < 0)
  ) {
    failures.push(`FAIL ${where}: \`expectedUnresolvedNext\` must be a non-negative integer`)
  }
}

/** Preserve integer and completeness contracts independently of expectations. */
export function validateCaseCounts(testCase, where, failures) {
  validateNextCounts(testCase, where, failures)
  if (!Number.isInteger(testCase.expectedTests) || testCase.expectedTests < 1) {
    failures.push(
      `FAIL ${where}: \`expectedTests\` must be a positive integer -- a case extracting zero ` +
        `tests measures nothing, however many expectations it declares`,
    )
  }
  if (typeof testCase.expectedIncomplete !== 'boolean') {
    failures.push(
      `FAIL ${where}: \`expectedIncomplete\` must be declared. It is what separates "compared ` +
        `and found different" from "never compared"; a case that does not say which one its ` +
        `silence is cannot be read as evidence of either`,
    )
  }
  if (
    testCase.expectedUnresolved !== undefined &&
    (!Number.isInteger(testCase.expectedUnresolved) || testCase.expectedUnresolved < 0)
  ) {
    failures.push(`FAIL ${where}: \`expectedUnresolved\` must be a non-negative integer`)
  }
}

/** Validate optional invocation tokens and the reason for a pending case. */
export function validateCaseOptions(testCase, where, failures) {
  if (testCase.arguments && !Array.isArray(testCase.arguments)) {
    failures.push(`FAIL ${where}: \`arguments\` must be an array of CLI tokens`)
  }
  if (
    testCase.pending !== undefined &&
    (typeof testCase.pending !== 'string' || testCase.pending.length < 20)
  ) {
    failures.push(
      `FAIL ${where}: \`pending\`, when set, must be a reason (20+ characters) naming the ` +
        `defect the case waits on -- an unexplained pending case is an unasserted expectation`,
    )
  }
}
