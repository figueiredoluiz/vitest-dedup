// Toolchain changes can shift instrumentation; keep the allowance fixed rather than widening it.
const TOLERANCE_PP = 0.2

/** Compare a percentage to its recorded floor without coercing missing or invalid measurements. */
export function checkCoverageFloor(failures, label, { measured, floor }) {
  // Undefined and NaN would otherwise make the floor comparison silently return false.
  if (!Number.isFinite(measured)) {
    failures.push(
      `${label}: the measured value is ${JSON.stringify(measured)}, not a number. A floor cannot ` +
        'be checked against a non-number, and a comparison that silently returns false is a ' +
        'passing gate over a failed measurement.',
    )
    return false
  }
  if (measured + TOLERANCE_PP < floor) {
    failures.push(
      `${label}: ${measured.toFixed(2)}% is below the recorded floor of ${floor}% ` +
        `(tolerance ${TOLERANCE_PP}pp). Coverage got worse. Add the tests, or -- if the drop is ` +
        'justified -- lower the floor in this script with the reason in the commit message.',
    )
    return false
  }
  return true
}
