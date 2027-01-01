import { ALL_RULES } from './fixture-directives.mjs'
import { describeMatcher } from './recall-runner.mjs'

/** Validate one identity-bearing matcher with its severity contract. */
function validateMatcher(entry, { where, field, needsSeverity }, failures) {
  const label = `${where} ${field} ${describeMatcher(entry)}`
  if (!ALL_RULES.has(entry.rule)) failures.push(`FAIL ${label}: unknown rule`)
  if (!entry.titles && !entry.locations) {
    failures.push(
      `FAIL ${label}: a matcher needs \`titles\` or \`locations\`. Rule alone matches the ` +
        `first finding of that rule, which passes on the wrong finding as an expectation ` +
        `and fails on the right one as a non-finding`,
    )
  }
  if (needsSeverity && !entry.severity) {
    failures.push(
      `FAIL ${label}: an asserted finding must declare its \`severity\`, so a rule silently ` +
        `downgraded to off still fails here`,
    )
  }
  if (!needsSeverity && entry.severity) {
    failures.push(
      `FAIL ${label}: \`expectedAbsent\` must not declare a severity -- absence is ` +
        `unconditional, and a severity would let the finding reappear at another level`,
    )
  }
}

/** Validate all four matcher populations without changing their empty-list defaults. */
export function validateMatchers(testCase, where, failures) {
  const groups = [
    ['expectedFindings', testCase.expectedFindings, true],
    ['expectedAbsent', testCase.expectedAbsent, false],
    ['knownMisses', testCase.knownMisses ?? [], true],
    ['knownFalsePositives', testCase.knownFalsePositives ?? [], true],
  ]
  for (const [field, entries, needsSeverity] of groups) {
    if (!Array.isArray(entries)) {
      failures.push(`FAIL ${where}: \`${field}\` must be an array`)
      continue
    }
    for (const entry of entries) validateMatcher(entry, { where, field, needsSeverity }, failures)
  }
}

/** Known misses retain their shared namespace and mechanism explanation. */
export function validateMisses(testCase, { where, missIds }, failures) {
  for (const miss of testCase.knownMisses ?? []) {
    if (!miss.id) failures.push(`FAIL ${where}: every known miss needs an \`id\``)
    if (!miss.reason || miss.reason.length < 40) {
      failures.push(
        `FAIL ${where}: known miss ${miss.id} needs a \`reason\` naming the mechanism. An ` +
          `unexplained known miss is an accepted regression wearing a different label`,
      )
    }
    if (missIds.has(miss.id)) failures.push(`FAIL ${where}: duplicate known-miss id ${miss.id}`)
    missIds.add(miss.id)
  }
}

/** Known false positives retain the exact-count and shared-identity contracts. */
export function validateFalsePositives(testCase, { where, missIds }, failures) {
  for (const miss of testCase.knownFalsePositives ?? []) {
    if (!miss.id) failures.push(`FAIL ${where}: every known false positive needs an \`id\``)
    if (
      miss.expectCount !== undefined &&
      (!Number.isInteger(miss.expectCount) || miss.expectCount < 1)
    ) {
      failures.push(
        `FAIL ${where}: known false positive ${miss.id} \`expectCount\` must be a positive ` +
          `integer -- the number of active findings the entry is declared to classify`,
      )
    }
    if (!miss.reason || miss.reason.length < 40) {
      failures.push(
        `FAIL ${where}: known false positive ${miss.id} needs a \`reason\` naming the ` +
          `mechanism. An unexplained known false positive is a suppressed finding wearing a ` +
          `different label`,
      )
    }
    if (missIds.has(miss.id)) {
      failures.push(`FAIL ${where}: duplicate known id ${miss.id} (known-miss and known-false-positive ids share one namespace)`)
    }
    missIds.add(miss.id)
  }
}
