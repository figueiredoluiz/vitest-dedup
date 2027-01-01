import assert from 'node:assert/strict'
import test from 'node:test'
import { docLines, inspect } from './check-doc-accuracy.mjs'

test('Rust character literals cannot hide the documentation that follows them', () => {
  for (const character of ["'\"'", "'\\''", "'\\n'", "'\\u{1f980}'", "b'\\x22'"]) {
    const type = character.startsWith('b') ? 'u8' : 'char'
    const source = `const C: ${type} = ${character};\n/// Actual documentation.\n`
    assert.deepEqual(docLines('src/owned.rs', source).filter(line => line !== null), ['Actual documentation.'])
    const broken = source + '/// ```json\n/// {"broken": true,}\n/// ```\n'
    const result = inspect([{ path: 'src/owned.rs', source: broken }])
    assert.equal(result.problems.length, 1)
    assert.match(result.problems[0], /does not parse as JSON/)
  }
})
