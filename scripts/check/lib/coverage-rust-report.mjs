/** Require the producer's totals and measured-file population before reading either. */
function requireMeasurements(data) {
  if (!data?.totals || !Array.isArray(data.files)) {
    throw new Error('the llvm-cov report carries no totals or file list; nothing was measured')
  }
}

/** Reject absent or non-integer counts before a population-floor comparison can accept them. */
function requireInstrumentedCount(instrumented) {
  // Type before floor: undefined compares false against the minimum, silently passing it.
  if (!Number.isInteger(instrumented)) {
    throw new Error(
      `the llvm-cov report's totals.lines.count is ${JSON.stringify(instrumented)}, not an ` +
        'integer; this gate and cargo-llvm-cov disagree about the report schema',
    )
  }
}

/** Return the original first Rust coverage entry after the existing schema checks succeed. */
export function rustCoverageData(report) {
  const data = report.data?.[0]
  requireMeasurements(data)
  requireInstrumentedCount(data.totals.lines?.count)
  return data
}
