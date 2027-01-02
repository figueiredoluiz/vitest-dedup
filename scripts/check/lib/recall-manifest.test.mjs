import assert from 'node:assert/strict'
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'
import { ALL_RULES } from './fixture-directives.mjs'
import { validateManifest } from './recall-manifest.mjs'

/** Fictional source-independent labels: every rule has both roles and every pair a reason. */
function manifest() {
  const rules = [...ALL_RULES]
  return {
    schemaVersion: 1, minimumCases: rules.length * 2, knownMissBaseline: 0,
    knownFalsePositiveBaseline: 0, minimumRecall: 0.9, recallDestination: 0.98,
    cases: rules.flatMap(rule => ['positive', 'negative'].map(role => ({
      name: `${rule}-${role}`, path: 'owned', rule, role, expectedTests: 2,
      expectedIncomplete: false, expectedUnresolved: 0,
      expectedFindings: role === 'positive' ? [{ rule, severity: 'warning', titles: ['left', 'right'] }] : [],
      expectedAbsent: role === 'negative' ? [{ rule, titles: ['left', 'right'] }] : [],
      origin: 'synthetic', verdict: 'reviewed', classifiedAt: '2026-10-20',
    }))),
    mixedRuleCoverage: rules.flatMap((a, i) => rules.slice(i + 1).map(b => ({ pair: [a, b], cannotCoOccur: 'Owned structural reason for this independent schema control.' }))),
  }
}

/** Each test owns a directory census and returns the actual validator's diagnostics. */
function fixture(t) {
  const root = mkdtempSync(join(tmpdir(), 'recall-schema-'))
  t.after(() => rmSync(root, { recursive: true, force: true }))
  mkdirSync(join(root, 'owned'))
  const validate = value => { const failures = []; validateManifest(value, failures, root); return failures }
  return { root, validate }
}

test('a complete manifest passes and missing root fields or populations fail before execution', t => {
  const { root, validate } = fixture(t)
  assert.deepEqual(validate(manifest()), [])
  assert.throws(() => validate({ ...manifest(), schemaVersion: 2 }), /schemaVersion/)
  for (const field of ['minimumCases', 'knownMissBaseline', 'knownFalsePositiveBaseline', 'minimumRecall', 'recallDestination']) {
    assert.match(validate({ ...manifest(), [field]: 'unknown' }).join('\n'), new RegExp(field))
  }
  assert.match(validate({ ...manifest(), cases: null }).join('\n'), /cases.*array/)
  assert.match(validate({ ...manifest(), cases: [] }).join('\n'), /0 case\(s\) declared/)
  mkdirSync(join(root, 'orphan'))
  writeFileSync(join(root, 'manifest.json'), '{}')
  assert.match(validate(manifest()).join('\n'), /orphan.*not referenced/)
})

test('case identity, integer counts and optional boundaries have deciding refusal controls', t => {
  const { validate } = fixture(t)
  const cases = [
    ['name', '', /name.*non-empty/], ['rule', 'invented', /unknown rule/], ['role', 'invented', /role must/],
    ['expectedTests', 0, /expectedTests/], ['expectedTests', 1.5, /expectedTests/],
    ['expectedIncomplete', undefined, /expectedIncomplete/], ['expectedIncompleteNext', 'false', /expectedIncompleteNext/],
    ['expectedUnresolved', -1, /expectedUnresolved/], ['expectedUnresolvedNext', 0.5, /expectedUnresolvedNext/],
    ['arguments', 'tokens', /arguments/], ['pending', 'x'.repeat(19), /pending/],
  ]
  for (const [field, value, message] of cases) {
    const input = manifest(); input.cases[0][field] = value
    assert.match(validate(input).join('\n'), message, field)
  }
  const accepted = manifest()
  Object.assign(accepted.cases[0], { pending: 'x'.repeat(20), expectedTests: 1, expectedIncompleteNext: false, expectedUnresolvedNext: 0, arguments: [] })
  assert.deepEqual(validate(accepted), [])
  accepted.cases[1].name = accepted.cases[0].name
  assert.match(validate(accepted).join('\n'), /duplicate case name/)
})

test('all matcher populations require identity, severity policy and unique known identities', t => {
  const { validate } = fixture(t)
  for (const [field, entry, diagnostic] of [
    ['expectedFindings', {}, /unknown rule/],
    ['expectedFindings', { rule: 'duplicate-test' }, /matcher needs/],
    ['expectedFindings', { rule: 'duplicate-test', titles: ['a'] }, /declare its.*severity/],
    ['expectedAbsent', { rule: 'duplicate-test', titles: ['a'], severity: 'warning' }, /must not declare a severity/],
    ['knownMisses', { rule: 'duplicate-test', severity: 'error', locations: ['a:1'] }, /known miss needs an.*id/],
    ['knownFalsePositives', { rule: 'duplicate-test', severity: 'error', locations: ['a:1'], id: 'fp', reason: 'x'.repeat(40), expectCount: 0 }, /expectCount/],
  ]) {
    const input = manifest(); input.cases[0][field] = [entry]
    assert.match(validate(input).join('\n'), diagnostic, field)
  }
  const input = manifest()
  input.cases[0].knownMisses = [{ rule: 'duplicate-test', titles: ['a'], severity: 'error', id: 'shared', reason: 'x'.repeat(40) }]
  assert.deepEqual(validate(input), [])
  input.cases[0].knownFalsePositives = [{ ...input.cases[0].knownMisses[0], expectCount: 1 }]
  assert.match(validate(input).join('\n'), /duplicate known id shared/)
  input.cases[0].knownMisses.push(input.cases[0].knownMisses[0])
  assert.match(validate(input).join('\n'), /duplicate known-miss id shared/)
})

test('mixed coverage distinguishes pair validity, duplicate identities and actual co-occurrence', t => {
  const { validate } = fixture(t)
  for (const [entry, diagnostic] of [
    [{ pair: [] }, /exactly two/], [{ pair: ['duplicate-test', 'invented'] }, /distinct rules/],
    [{ pair: ['duplicate-test', 'duplicate-test'] }, /distinct rules/],
    [{ pair: ['duplicate-test', 'redundant-hook'] }, /exactly one of/],
    [{ pair: ['duplicate-test', 'redundant-hook'], case: 'missing' }, /does not declare/],
    [{ pair: ['duplicate-test', 'redundant-hook'], case: 'duplicate-test-positive' }, /include no.*redundant-hook/],
  ]) {
    const input = manifest(); input.mixedRuleCoverage = [entry]
    assert.match(validate(input).join('\n'), diagnostic)
  }
  const input = manifest()
  assert.match(validate({ ...input, mixedRuleCoverage: null }).join('\n'), /must be an array/)
  const first = input.mixedRuleCoverage[0]
  input.mixedRuleCoverage.push({ ...first, pair: [...first.pair].reverse() })
  assert.match(validate(input).join('\n'), /more than once/)
  input.mixedRuleCoverage.pop()
  const [a, b] = first.pair
  const covered = input.cases.find(entry => entry.rule === a && entry.role === 'positive')
  covered.expectedFindings.push({ rule: b, titles: ['a', 'b'], severity: 'warning' })
  input.mixedRuleCoverage[0] = { pair: [a, b], case: covered.name }
  assert.deepEqual(validate(input), [])
})

test('a malformed matcher population and an unexplained known false positive never pass as empty', t => {
  const { validate } = fixture(t)
  const invalid = manifest()
  invalid.cases[0].expectedFindings = 'findings'
  assert.match(validate(invalid).join('\n'), /expectedFindings.*must be an array/)
  const explained = manifest()
  explained.cases[0].knownFalsePositives = [{ id: 'owned-fp', rule: 'duplicate-test', titles: ['a'], severity: 'warning', reason: 'x'.repeat(39) }]
  assert.match(validate(explained).join('\n'), /known false positive owned-fp needs a.*reason/)
  explained.cases[0].knownFalsePositives[0].reason += 'x'
  assert.deepEqual(validate(explained), [])
})
