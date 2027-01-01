/** Read one anchored decimal counter; only a missing optional line defaults to zero. */
function summaryCount(output, label, optional = false) {
  const match = output.match(new RegExp(`^[#ℹ] ${label}(?: (.*))?$`, 'm'))
  if (!match) return optional ? 0 : NaN
  return /^\d+$/.test(match[1] ?? '') ? Number(match[1]) : NaN
}

/** Read safe counters before grading status and work; only an absent skip line defaults to zero. */
function readSummary(output) {
  const count = label => summaryCount(output, label)
  const pass = count('pass')
  const fail = count('fail')
  const skipped = summaryCount(output, 'skip(?:ped)?', true)
  if (![pass, fail, skipped].every(Number.isSafeInteger)) {
    return { problem: 'could not read safe pass/fail/skip counters from the test output' }
  }
  return { pass, fail, skipped }
}

/** Validate a Node test-run summary before a wrapper can report success. */
export function judgeTestSummary(output, { failed = false, minimumTests, allowSkipped = false }) {
  const summary = readSummary(output)
  if (summary.problem) return summary
  const { pass, fail, skipped } = summary
  if (failed || fail > 0) return { problem: `${fail} test(s) failed` }
  const ran = pass + (allowSkipped ? skipped : 0)
  if (ran < minimumTests) return { problem: `only ${ran} test(s) ran, expected at least ${minimumTests}` }
  return { pass, fail, skipped, ran, problem: null }
}
