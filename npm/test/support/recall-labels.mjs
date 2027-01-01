import assert from 'node:assert/strict'
import { buildRecallLabels } from '../../../scripts/check/lib/corpus-labels.mjs'

const labels = { origin: 'synthetic', verdict: 'generated', classifiedAt: '2026-10-20' }

/** A case with one expected finding and one expected absence. */
export function makeCase(name, overrides = {}) {
  return {
    name,
    path: name,
    rule: 'duplicate-test',
    role: 'positive',
    ...labels,
    expectedTests: 2,
    expectedIncomplete: false,
    expectedFindings: [{ rule: 'duplicate-test', severity: 'error', titles: ['a', 'b'] }],
    expectedAbsent: [{ rule: 'duplicate-test-name', titles: ['a', 'b'] }],
    ...overrides,
  }
}

/** A schema-version-1 manifest holding exactly the given cases. */
export function manifestOf(...cases) {
  return { schemaVersion: 1, cases }
}

/** Runs the adapter and returns the thrown message, failing the test if nothing is thrown. */
export function problemsOf(manifest) {
  try {
    buildRecallLabels(manifest)
  } catch (error) {
    return error.message
  }
  return assert.fail('expected the adapter to throw')
}
