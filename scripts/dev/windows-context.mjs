import { readFileSync } from 'node:fs'
import { masked } from '../check/lib/rust-test-modules.mjs'

// Plain test guards do not distinguish targets. Other predicates may change code selection.
const CONDITIONAL = /(?:# *(?:! *)?\[ *cfg(?:_attr)? *\(|(?<!\p{XID_Continue})cfg(?:_select)? *! *[[({])(?! *(?:test|not *\( *test *\)) *[\])}])/u

/** Determine whether the patch contains a conditional guard or leaves source context unknown. */
function needsWindows(patch, limit) {
  for (const file of patch.split(/^diff --git /m).slice(1)) {
    const [, ...hunks] = file.split(/^@@ /m)
    const bounds = /^-[01](?:,(\d+))? \+[01](?:,(\d+))? @@/.exec(hunks[0] ?? '')
    // Use the source counts, since trailing blank lines may be absent from the rendered patch.
    if (hunks.length !== 1 || !bounds || bounds.slice(1).some(count => Number(count) >= limit)) return true
    const lines = hunks[0].split('\n').slice(1)
    for (const marker of ['-', '+']) {
      const source = lines.filter(line => line[0] === ' ' || line[0] === marker).map(line => line.slice(1)).join('\n')
      let lexical = masked(source)
      // A shebang is not Rust source. A bracket after the trivia makes it an inner attribute.
      if (/^\uFEFF?#!/.test(source) && !/^\uFEFF?#!\p{Pattern_White_Space}*\[/u.test(lexical)) {
        lexical = masked(source.replace(/^[^\n]*\n?/, ''))
      }
      // Match the tokens after normalizing Rust identifier spelling and whitespace.
      const code = lexical
        .replace(/(?<!\p{XID_Continue})r#(?=[_\p{XID_Start}])/gu, '')
        .replace(/\p{Pattern_White_Space}+/gu, ' ')
      if (CONDITIONAL.test(code)) return true
    }
  }
  return false
}

process.stdout.write(needsWindows(readFileSync(0, 'utf8'), Number(process.argv[2])) ? 'windows\n' : 'clear\n')
