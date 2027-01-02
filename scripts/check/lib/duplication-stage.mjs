import * as fs from 'node:fs'
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { dirname, join, sep } from 'node:path'
import { splitRustTestModules } from './rust-test-modules.mjs'
import { MIN_LINES, SCOPES, RUST_SOURCES, JS_TESTS, JS_PRODUCTION, isTestOnlyRustFile, legacyRustTest } from './duplication-scope.mjs'

const expand = (patterns, root) =>
  [...new Set([patterns].flat().flatMap((pattern) => fs.globSync(pattern, { cwd: root })))]
    .filter((path) => !path.includes(`${sep}node_modules${sep}`))
    .sort()

/** Stages every scope's files into `<stage>/<scope-id>/`, returning the per-file line maps. */
export function stage(stageRoot, root) {
  const staged = new Map(SCOPES.map((scope) => [scope.id, new Map()]))
  let adjacencyJoins = 0
  // Lines in a half too short for jscpd to ever report a clone from (`--min-lines 5`). Staging
  // them would make jscpd drop the file from its statistics -- it has nothing to tokenize -- and
  // the exact file-count assertion below would then fail on a file that never mattered. They are
  // counted and printed rather than silently dropped: the only one today is `analysis.rs`'s
  // two-line `#[cfg(test)] mod tests;` declaration.
  let belowMinLines = 0

  const place = (scopeId, path, text, lineMap) => {
    const dropped = placeFile({ stageRoot, staged, scopeId, path, text, lineMap })
    if (scopeId !== 'rust-all-tests' || !legacyRustTest(path)) belowMinLines += dropped
  }

  adjacencyJoins = stageRust(root, place)

  const jsTests = new Set(expand(JS_TESTS, root))
  for (const [scopeId, patterns] of [
    ['js', JS_PRODUCTION],
    ['js-tests', JS_TESTS],
  ]) {
    const files = expand(patterns, root).filter(
      (path) => (scopeId === 'js-tests') === jsTests.has(path),
    )
    if (files.length === 0) throw new Error(`no files matched for scope ${scopeId}`)
    for (const path of files) {
      const source = readFileSync(join(root, path), 'utf8')
      const lines = source.split('\n')
      if (lines[lines.length - 1] === '') lines.pop()
      place(
        scopeId,
        path,
        source,
        lines.map((_, index) => index + 1),
      )
    }
  }

  return { staged, adjacencyJoins, belowMinLines }
}

/** Retain eligible source text and its original line positions for one scope. */
function placeFile({ stageRoot, staged, scopeId, path, text, lineMap }) {
  if (lineMap.length < MIN_LINES) {
    return lineMap.length
  }
  const destination = join(stageRoot, scopeId, path)
  mkdirSync(dirname(destination), { recursive: true })
  writeFileSync(destination, text)
  staged.get(scopeId).set(path, { lineMap, lines: lineMap.length })
  return 0
}

/** Partition Rust production and test sources while preserving the legacy ratchet population. */
function stageRust(root, place) {
  let joins = 0
  const rustFiles = expand(RUST_SOURCES, root)
  if (rustFiles.length === 0) {
    throw new Error(`no Rust sources matched ${RUST_SOURCES} under ${root}`)
  }
  for (const path of rustFiles) {
    const source = readFileSync(join(root, path), 'utf8')
    if (isTestOnlyRustFile(path)) {
      const lines = source.split('\n')
      if (lines[lines.length - 1] === '') lines.pop()
      const lineMap = lines.map((_, index) => index + 1)
      place('rust-all-tests', path, source, lineMap)
      if (legacyRustTest(path)) place('rust-tests', path, source, lineMap)
      continue
    }
    const split = splitRustTestModules(source)
    joins += split.adjacencyJoins
    if (split.production.lineMap.length > 0) {
      place('rust', path, split.production.text, split.production.lineMap)
    }
    if (split.tests.lineMap.length > 0) {
      place('rust-tests', path, split.tests.text, split.tests.lineMap)
      place('rust-all-tests', path, split.tests.text, split.tests.lineMap)
    }
  }

  return joins
}
