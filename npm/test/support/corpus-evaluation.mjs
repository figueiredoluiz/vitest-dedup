import { buildRecallLabels } from '../../../scripts/check/lib/corpus-labels.mjs'
import { evaluateCase } from '../../../scripts/check/lib/corpus-evaluation.mjs'

export const meta = { origin: 'synthetic', verdict: 'generated', classifiedAt: '2026-10-20' }
export const reason = 'r'.repeat(40)

/** A jsonl finding record. */
export function finding(overrides = {}) {
  return {
    type: 'finding',
    rule: 'duplicate-test',
    severity: 'error',
    baselined: false,
    titles: ['a', 'b'],
    locations: [
      { path: 'a.test.ts', line: 3 },
      { path: 'b.test.ts', line: 3 },
    ],
    ...overrides,
  }
}

/** A jsonl `test` record. */
export function testRecord(overrides = {}) {
  return {
    type: 'test',
    path: 'a.test.ts',
    line: 3,
    title: 'a',
    comparable: true,
    trivial: false,
    alpha: 'x',
    structural: 'x',
    behavior: 'x',
    contextKey: 'x',
    modifierKey: 'x',
    ...overrides,
  }
}

/** A manifest case, satisfied by {@link observation}. */
export function makeCase(overrides = {}) {
  return {
    expectedTests: 2,
    expectedIncomplete: false,
    ...meta,
    name: 'c',
    path: 'c',
    role: 'positive',
    rule: 'duplicate-test',
    expectedFindings: [{ rule: 'duplicate-test', severity: 'error', titles: ['a', 'b'] }],
    expectedAbsent: [{ rule: 'duplicate-test-name', titles: ['a', 'b'] }],
    ...overrides,
  }
}

/** The records of a two-test run, with `middle` records between the tests and the summary. */
export function stream(middle = [], second = {}) {
  return [testRecord(), testRecord({ path: 'a.test.ts', line: 7, title: 'b', ...second }), ...middle, { type: 'summary', testsAnalyzed: 2, incomplete: false }]
}

/** The observation of {@link makeCase}: two tests, one finding. */
export function observation(overrides = {}) {
  const records = overrides.records ?? stream([finding()], { alpha: 'y' })
  const findings = records.filter((record) => record?.type === 'finding').length
  return {
    label: 'c (c)',
    directoryPresent: true,
    sourceFiles: ['a.test.ts'],
    summary: { type: 'summary', testsAnalyzed: 2, incomplete: false, unresolvedTests: 0, recordCount: findings },
    ...overrides,
    records,
  }
}

/** Evaluates `testCase` against `obs`. */
export function evaluate(testCase, obs = observation()) {
  const labels = buildRecallLabels({ schemaVersion: 1, cases: [testCase] })
  return evaluateCase(labels.cases[0], labels.expectations, obs)
}

/** The status of the expectation with id `id` in an evaluated case. */
export function statusOf(evaluated, id) {
  return evaluated.expectations.find((outcome) => outcome.id === id).status
}

/** Evaluates a list of cases the way the command does. */
export function evaluateAll(cases, observations) {
  const labels = buildRecallLabels({ schemaVersion: 1, cases })
  return {
    labels,
    evaluated: labels.cases.map((label, index) =>
      evaluateCase(label, labels.expectations.filter((e) => e.caseName === label.name), observations[index]),
    ),
  }
}
