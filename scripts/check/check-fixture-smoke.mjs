#!/usr/bin/env node
// Independent work and rule-retention floors for the end-to-end fixture smoke run.
import { readFileSync } from 'node:fs'
import { runAsGate } from './lib/gate-main.mjs'

export const REQUIRED_RULES = Object.freeze([
  'cross-file-duplicate', 'duplicate-each-row', 'duplicate-suite', 'duplicate-test',
  'duplicate-test-name', 'near-duplicate-test', 'parameterization-candidate', 'redundant-hook',
])

/** A missing or wrong-typed count must fail before its floor comparison. */
function checkCount(report, field, floor) {
  if (!Number.isInteger(report[field]) || report[field] < 0) throw new Error(`report field ${field} must be a non-negative integer`)
  if (report[field] < floor) throw new Error(`only ${report[field]} ${field}; expected at least ${floor}`)
}

/** Read rule identities only from a real population of valid finding records. */
function findingRules(findings) {
  if (!Array.isArray(findings)) throw new Error('report field findings must be an array')
  const rules = new Set(findings.map((finding, index) => {
    if (typeof finding?.rule !== 'string' || finding.rule === '') throw new Error(`findings[${index}] carries no non-empty rule string`)
    return finding.rule
  }))
  if (findings.length < 1405) throw new Error(`only ${findings.length} findings; expected at least 1405`)
  return rules
}

/** Reject missing counts before comparisons, then require each default-enabled rule by identity. */
export function validateSmoke(report) {
  if (typeof report?.schemaVersion !== 'string') throw new Error('report field schemaVersion must be a string')
  // Measured fixture population: 1,469 files, 7,144 tests and 1,757 findings.
  checkCount(report, 'filesAnalyzed', 1175)
  checkCount(report, 'testsAnalyzed', 5715)
  const rules = findingRules(report.findings)
  for (const rule of REQUIRED_RULES) {
    if (!rules.has(rule)) throw new Error(`fixture smoke run lost rule ${rule}`)
  }
  return `findings: ${report.findings.length}, tests: ${report.testsAnalyzed}, files: ${report.filesAnalyzed}, rules: ${[...rules].sort().join(', ')}`
}

/** Read the emitted report and preserve the standard gate's error and exit contract. */
function main() {
  const message = validateSmoke(JSON.parse(readFileSync(process.argv[2] ?? 'reports/ci.json', 'utf8')))
  return { status: 0, lines: [message] }
}

runAsGate(import.meta.url, main, 'fixture smoke')
