import assert from 'node:assert/strict'
import { readFileSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { test } from 'node:test'
import { ALL_RULES, OFF_BY_DEFAULT_RULES, enumerateFixtures } from './fixture-directives.mjs'
import { DEFAULT_OFF_RULES } from './corpus-evaluation.mjs'

/**
 * The rule ids `Rule::id` returns, read from the Rust source: every `Self::Variant => "kebab-id"`
 * arm inside `pub fn id(&self)`. The match is exhaustive, so the arms ARE `Rule::ALL`'s names.
 */
function rustRuleIds(source) {
  const start = source.indexOf('pub fn id(&self)')
  assert.ok(start >= 0, 'src/model.rs no longer has `pub fn id(&self)`; the parity source moved')
  const end = source.indexOf('\n    }\n', start)
  assert.ok(end > start, 'src/model.rs: could not find the end of `Rule::id`; an unmatched marker would slice the whole file')
  const body = source.slice(start, end)
  return [...body.matchAll(/Self::\w+ => "([a-z-]+)"/g)].map((m) => m[1])
}

/** Rule ids whose `default_severity` match arm returns `Severity::Off`. */
function rustOffRuleIds(source) {
  const variants = new Map()
  const idStart = source.indexOf('pub fn id(&self)')
  const idEnd = source.indexOf('\n    }\n', idStart)
  for (const match of source.slice(idStart, idEnd).matchAll(/Self::(\w+) => "([a-z-]+)"/g)) {
    variants.set(match[1], match[2])
  }

  const severityStart = source.indexOf('pub fn default_severity(&self)')
  assert.ok(severityStart >= 0, 'src/model.rs no longer has `pub fn default_severity(&self)`')
  const severityEnd = source.indexOf('\n    }\n', severityStart)
  assert.ok(severityEnd > severityStart, 'src/model.rs: could not find the end of `Rule::default_severity`')
  const body = source.slice(severityStart, severityEnd)
  return [...body.matchAll(/((?:Self::\w+\s*\|\s*)*Self::\w+)\s*=>\s*Severity::Off/g)]
    .flatMap(match => [...match[1].matchAll(/Self::(\w+)/g)].map(([, variant]) => {
      const id = variants.get(variant)
      assert.ok(id, `default severity names unknown rule variant ${variant}`)
      return id
    }))
}

test('default severity parity includes every variant in an or-pattern arm', () => {
  const source = 'impl Rule {\n    pub fn id(&self) -> &str {\n        match self {\n' +
    '            Self::A => "rule-a", Self::B => "rule-b", Self::C => "rule-c",\n        }\n    }\n' +
    '    pub fn default_severity(&self) -> Severity {\n        match self {\n' +
    '            Self::A | Self::B => Severity::Off, Self::C => Severity::Warning,\n        }\n    }\n}\n'
  assert.deepEqual(rustOffRuleIds(source), ['rule-a', 'rule-b'])
})

test('the extractor reads every id arm and nothing else', () => {
  const ids = rustRuleIds(
    'impl Rule {\n    pub fn id(&self) -> &str {\n        match self {\n' +
      '            Self::A => "rule-a",\n            Self::B => "rule-b",\n        }\n    }\n' +
      '    pub fn other(&self) -> &str {\n        match self {\n            Self::A => "not-a-rule",\n        }\n    }\n}\n',
  )
  assert.deepEqual(ids, ['rule-a', 'rule-b'])
})

test('the JS rule table mirrors Rule::ALL exactly, so no Rust rule can escape the JS gates', () => {
  // `ALL_RULES` feeds the recall floor and the external-corpus retention floor. A rule added to
  // `Rule::ALL` without a verdict here would be invisible to both: neither floor could name it as
  // uncovered. The reverse -- a JS rule Rust no longer has -- would make a fixture expectation
  // parse for a rule that cannot fire. Both directions are one set comparison.
  const rust = rustRuleIds(readFileSync(new URL('../../../src/model.rs', import.meta.url), 'utf8'))
  assert.ok(rust.length >= 9, `premise: Rust has at least nine rules, read ${rust.length}`)
  assert.deepEqual(new Set(rust), new Set(ALL_RULES))
  assert.equal(new Set(rust).size, rust.length, 'Rule::id maps two variants to one id')
})

test('the JS off-by-default set mirrors Rust so supplemental retention cannot mask regressions', () => {
  const source = readFileSync(new URL('../../../src/model.rs', import.meta.url), 'utf8')
  const shipped = new Set(rustOffRuleIds(source))
  assert.deepEqual(shipped, OFF_BY_DEFAULT_RULES)
  assert.deepEqual(new Set(DEFAULT_OFF_RULES), shipped)
})

test('enumerateFixtures admits every test-named extension and keeps helpers as known siblings only', () => {
  const dir = mkdtempSync(join(tmpdir(), 'fixture-enum-'))
  try {
    const files = ['b.spec.tsx', 'a.test.ts', 'c.bench.mjs', 'd.test.cjs', 'helper.ts', 'notes.md', 'e.test.ts.bak']
    for (const name of files) writeFileSync(join(dir, name), '')
    mkdirSync(join(dir, 'sub.test.ts'))
    const { fixtureNames, knownFiles } = enumerateFixtures(dir)
    assert.equal(fixtureNames.length, 4, 'four test-named files are fixtures')
    assert.deepEqual(fixtureNames, ['a.test.ts', 'b.spec.tsx', 'c.bench.mjs', 'd.test.cjs'])
    assert.ok(knownFiles.has('helper.ts'), 'a helper sibling is a nameable participant file')
    assert.ok(!fixtureNames.includes('helper.ts'), 'a helper is never parsed as a fixture')
    assert.ok(!knownFiles.has('notes.md') && !knownFiles.has('e.test.ts.bak'))
    assert.ok(!knownFiles.has('sub.test.ts'), 'a directory named like a test is not a file')
  } finally {
    rmSync(dir, { recursive: true, force: true })
  }
})
