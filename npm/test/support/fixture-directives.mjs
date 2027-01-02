import { parseFixture } from '../../../scripts/check/lib/fixture-directives.mjs'

export const OWN_FILE = 'a.test.ts'
export const KNOWN_FILES = new Set([
  'a.test.ts',
  'b.test.ts',
  'sibling.spec.js',
  'component.test.tsx',
  'weight.bench.ts',
  'units.ts',
  'legacy.test.mjs',
])

/** Parses `lines` (comment bodies, without the leading `//`) as one fixture's directives. */
export function parse(lines) {
  const source = ['// fixture header prose', ...lines.map((line) => `// ${line}`)].join('\n')
  return parseFixture(source, OWN_FILE, KNOWN_FILES)
}

/** The smallest well-formed `rule=none` expectation: two participants, one isolation claim. */
export const NEGATIVE = [
  '@vitest-dedup:extracted 2',
  '@vitest-dedup:expect rule=none verdict=distinct severity=none',
  '@vitest-dedup:isolates literal',
  '@vitest-dedup:participant L10 "first"',
  '@vitest-dedup:participant L20 "second"',
]
/** The smallest well-formed positive expectation. */
export const POSITIVE = [
  '@vitest-dedup:extracted 2',
  '@vitest-dedup:expect rule=duplicate-test verdict=redundant severity=error',
  '@vitest-dedup:participant L10 "first"',
  '@vitest-dedup:participant L20 "second"',
]
