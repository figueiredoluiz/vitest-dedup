import assert from 'node:assert/strict'
import { globSync, mkdtempSync, readFileSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'
import { generateCorpus } from './memory-corpus.mjs'

/** Wide distribution bounds detect weight collapse without turning a deterministic seed into a snapshot. */
function proportion(label, count, population, { low, high }) {
  assert.ok(population > 100, `${label}: population is missing`)
  const fraction = count / population
  assert.ok(fraction >= low && fraction <= high, `${label}: ${count}/${population} = ${fraction}, expected ${low}..${high}`)
}

test('the generated file and declaration populations retain the advertised weighted mix', t => {
  const root = mkdtempSync(join(tmpdir(), 'memory-proportions-'))
  t.after(() => rmSync(root, { recursive: true, force: true }))
  generateCorpus({ root, tests: 20_000 })
  const files = globSync('packages/**/*.test.ts', { cwd: root }).map(path => readFileSync(join(root, path), 'utf8'))
  const source = files.join('\n')
  const count = expression => (source.match(expression) ?? []).length
  const declarations = count(/\btest(?:\.[a-z]+)*\(/g)
  proportion('files with hooks', files.filter(text => /\b(?:before|after)(?:Each|All)\(/.test(text)).length, files.length, { low: 0.45, high: 0.8 })
  proportion('files with mocks', files.filter(text => /\bvi\.mock\(/.test(text)).length, files.length, { low: 0.2, high: 0.4 })
  proportion('table declarations', count(/\btest\.(?:each|for)\(/g), declarations, { low: 0.08, high: 0.16 })
  proportion('modified declarations', count(/\btest\.(?:skip|todo|concurrent)\(/g), declarations, { low: 0.04, high: 0.12 })
})
