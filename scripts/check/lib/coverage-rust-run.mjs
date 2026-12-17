import { missingTestTargets } from './coverage-platform.mjs'

/** Count successful tests and retain the work-performed failure before reading target inventory. */
export function checkRustTestCount(log, minimum, failures) {
  const ran = [...log.matchAll(/test result: ok\. (\d+) passed/g)].reduce(
    (sum, match) => sum + Number(match[1]),
    0,
  )
  if (ran < minimum) {
    failures.push(
      `rust: the coverage run executed ${ran} test(s), floor is ${minimum}. ` +
        'A coverage percentage over a suite that did not run is not a measurement.',
    )
  }
  return ran
}

/** Require every integration target's recorded execution even when the aggregate count is high. */
export function checkRustTestTargets(log, targets, failures) {
  const missing = missingTestTargets(log, targets)
  if (missing.length) failures.push(`rust: the coverage run did not run these test targets: ${missing.join(', ')}`)
}
