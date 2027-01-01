// Tests for the corpus evaluator's measurement. Every classification is driven with a fabricated
// observation, and each status has a neighbour one edit away so a matcher that always says
// "satisfied" (or never does) fails here rather than reading as a clean corpus.
import assert from 'node:assert/strict'
import { mkdirSync, mkdtempSync, symlinkSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'

import { configuredRules, disabledRules } from './corpus-evaluation.mjs'

import { makeCase, observation, evaluate } from '../../../npm/test/support/corpus-evaluation.mjs'

test('rule severities come from the nearest configuration file or --config, and the command line wins', () => {
  const root = mkdtempSync(join(tmpdir(), 'corpus-config-'))
  mkdirSync(join(root, 'a', 'b'), { recursive: true })
  writeFileSync(join(root, '.vitest-dedup.json'), JSON.stringify({ rules: { 'subsumed-test': 'warning', 'duplicate-test': 'off' } }))
  writeFileSync(join(root, 'a', 'own.json'), JSON.stringify({ rules: { 'near-duplicate-test': 'off' } }))
  writeFileSync(join(root, 'a', 'bad.json'), '{ not json')
  const below = join(root, 'a', 'b')
  assert.deepEqual(configuredRules(below, []), { 'subsumed-test': 'warning', 'duplicate-test': 'off' }, 'found walking up')
  assert.deepEqual(configuredRules(below, ['--config', join(root, 'a', 'own.json')]), { 'near-duplicate-test': 'off' })
  assert.deepEqual(configuredRules(below, [`--config=${join(root, 'a', 'own.json')}`]), { 'near-duplicate-test': 'off' })
  assert.deepEqual(configuredRules(below, ['--config', join(root, 'a', 'bad.json')]), {}, 'an unreadable file configures nothing')
  assert.deepEqual(configuredRules(below, ['--config']), {})
  const own = join(root, 'a', 'own.json')
  for (const spelling of [['-c', own], [`-c${own}`], [`-c=${own}`]]) {
    assert.deepEqual(configuredRules(below, spelling), { 'near-duplicate-test': 'off' }, spelling.join(' '))
  }
  assert.deepEqual(configuredRules(join(root, 'a'), ['--config', 'own.json']), { 'near-duplicate-test': 'off' }, 'relative to the analyzed directory')
  assert.deepEqual(configuredRules(below, ['--config', 'own.json']), {}, 'not to the working directory or an ancestor')
  assert.deepEqual(configuredRules(undefined, []), {})
  writeFileSync(join(root, 'a', '.vitest-dedup.json'), JSON.stringify({ rules: 'nope' }))
  assert.deepEqual(configuredRules(below, []), {}, 'the nearest file wins, even when its rules are malformed')

  const configured = { 'subsumed-test': 'warning', 'duplicate-test': 'off' }
  assert.deepEqual([...disabledRules([], configured)], ['duplicate-test'], 'a configured severity replaces the default')
  assert.deepEqual([...disabledRules(['--rule', 'duplicate-test=error'], configured)], [], 'the command line wins')
  assert.deepEqual([...disabledRules(['--rule', 'subsumed-test=off'], configured)].sort(), ['duplicate-test', 'subsumed-test'])
})

test('configuration is looked up from the real case directory, as the analyzer does', { skip: process.platform === 'win32' }, () => {
  const root = mkdtempSync(join(tmpdir(), 'corpus-link-'))
  mkdirSync(join(root, 'real', 'case'), { recursive: true })
  mkdirSync(join(root, 'corpus'))
  writeFileSync(join(root, 'real', '.vitest-dedup.json'), JSON.stringify({ rules: { 'duplicate-test': 'off' } }))
  symlinkSync(join(root, 'real', 'case'), join(root, 'corpus', 'case'))
  assert.deepEqual(configuredRules(join(root, 'corpus', 'case'), []), { 'duplicate-test': 'off' })
  assert.deepEqual(configuredRules(join(root, 'missing', 'case'), []), {}, 'an unresolvable directory is used as given')
})

test('a directory named like the configuration file is skipped, as the analyzer skips it', () => {
  const root = mkdtempSync(join(tmpdir(), 'corpus-dir-'))
  mkdirSync(join(root, 'case', '.vitest-dedup.json'), { recursive: true })
  writeFileSync(join(root, '.vitest-dedup.json'), JSON.stringify({ rules: { 'duplicate-test': 'off' } }))
  assert.deepEqual(configuredRules(join(root, 'case'), []), { 'duplicate-test': 'off' })
})

test('a case whose configuration file switches a rule off, or on, is read that way', () => {
  const root = mkdtempSync(join(tmpdir(), 'corpus-case-'))
  writeFileSync(join(root, '.vitest-dedup.json'), JSON.stringify({ rules: { 'duplicate-test-name': 'off' } }))
  const off = evaluate(makeCase(), observation({ caseRoot: root }))
  assert.equal(off.expectations.find((o) => o.kind === 'expected-absent').eligibility, 'not-compared')
  writeFileSync(join(root, '.vitest-dedup.json'), JSON.stringify({ rules: { 'duplicate-test-name': 'warning' } }))
  const on = evaluate(makeCase(), observation({ caseRoot: root }))
  assert.equal(on.expectations.find((o) => o.kind === 'expected-absent').eligibility, 'eligible')
})
