import { ALL_RULES } from './fixture-directives.mjs'

/** Canonical identity of an unordered rule pair. */
const pairKey = (a, b) => [a, b].sort().join('\n')

/** Validate one inventory entry before it contributes to the coverage census. */
function validateMixedEntry(entry, { seen, byName }, failures) {
  const where = `mixedRuleCoverage ${JSON.stringify(entry?.pair ?? entry)}`
  if (!Array.isArray(entry?.pair) || entry.pair.length !== 2) {
    failures.push(`FAIL ${where}: \`pair\` must name exactly two rules`)
    return
  }
  const [a, b] = entry.pair
  if (!ALL_RULES.has(a) || !ALL_RULES.has(b) || a === b) {
    failures.push(
      `FAIL ${where}: both members must be distinct rules the analyzer implements`,
    )
    return
  }
  if (seen.has(pairKey(a, b))) {
    failures.push(`FAIL ${where}: this pair is recorded more than once`)
    return
  }
  seen.add(pairKey(a, b))

  validateCoOccurrence(entry, where, byName, failures)
}

/** A valid pair must name one real co-occurrence case or one structural impossibility. */
function validateCoOccurrence(entry, where, byName, failures) {
  const [a, b] = entry.pair
  const hasCase = typeof entry.case === 'string' && entry.case !== ''
  const hasCannot = typeof entry.cannotCoOccur === 'string' && entry.cannotCoOccur.length >= 20
  if (hasCase === hasCannot) {
    failures.push(
      `FAIL ${where}: an entry names exactly one of \`case\` (the case covering the pair) or ` +
        `\`cannotCoOccur\` (a reason of 20+ characters naming the structural impossibility)`,
    )
    return
  }
  if (!hasCase) return
  const testCase = byName.get(entry.case)
  if (!testCase) {
    failures.push(`FAIL ${where}: names case "${entry.case}", which the manifest does not declare`)
    return
  }
  const firing = new Set((testCase.expectedFindings ?? []).map((finding) => finding.rule))
  for (const rule of [a, b]) {
    if (!firing.has(rule)) {
      failures.push(
        `FAIL ${where}: names case "${entry.case}", whose \`expectedFindings\` include no ` +
          `\`${rule}\` finding. Coverage means BOTH rules fire in the case -- one firing and ` +
          `one \`expectedAbsent\` does not observe the interference this inventory exists for`,
      )
    }
  }
}

/** Require every unordered pair to have real coverage or an explicit structural reason. */
export function validateMixedCoverage(manifest, failures) {
  if (!Array.isArray(manifest.mixedRuleCoverage)) {
    failures.push(
      `FAIL manifest: \`mixedRuleCoverage\` must be an array with one entry per unordered pair of ` +
        `distinct rules. Mixed-rule interference is invisible to single-rule cases, so every pair ` +
        `is either covered by a case or recorded as unable to co-occur`,
    )
    return
  }
  const byName = new Map(manifest.cases.map((testCase) => [testCase.name, testCase]))

  const expectedPairs = new Set()
  const rules = [...ALL_RULES]
  for (let i = 0; i < rules.length; i += 1) {
    for (let j = i + 1; j < rules.length; j += 1) {
      expectedPairs.add(pairKey(rules[i], rules[j]))
    }
  }
  const seen = new Set()
  for (const entry of manifest.mixedRuleCoverage) validateMixedEntry(entry, { seen, byName }, failures)
  for (const missing of expectedPairs) {
    if (!seen.has(missing)) {
      const [a, b] = missing.split('\n')
      failures.push(
        `FAIL mixedRuleCoverage: the pair [${a}, ${b}] is not recorded. Every pair of rules is ` +
          `either covered by a mixed case or recorded with \`cannotCoOccur\` naming why no single ` +
          `run can hold both defects`,
      )
    }
  }
}
