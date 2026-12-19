/** Keep the optional capture's existing numeric conversion and missing-value sentinel. */
function count(match) {
  return Number(match?.[1] ?? NaN)
}

/** Read spec-report counts, refusing absent or nonfinite mandatory pass/fail fields. */
export function jsTestSummary(testLog) {
  const pass = count(testLog.match(/^. pass (\d+)$/m))
  const fail = count(testLog.match(/^. fail (\d+)$/m))
  const skipped = count(testLog.match(/^. skip(?:ped)? (\d+)$/m))
  if (!Number.isFinite(pass) || !Number.isFinite(fail)) {
    throw new Error('could not read a pass/fail summary from the JS coverage run')
  }
  return { pass, fail, skipped }
}
