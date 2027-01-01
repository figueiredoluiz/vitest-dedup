import { chmodSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, relative } from 'node:path'
import { snapshot, changedFiles } from '../../../scripts/check/lib/output-equivalence.mjs'

/** Analyzer run record with defaults for every field a case does not set. */
export const run = (over = {}) => ({ status: 0, signal: null, stdout: '', stderr: '', files: null, ...over })

/** Runs `check` with a fresh temporary directory, removed afterwards. */
export function withTemporary(check) {
  const root = mkdtempSync(join(tmpdir(), 'equivalence-test-'))
  try {
    check(root)
  } finally {
    rmSync(root, { recursive: true, force: true })
  }
}

/** Paths and values of `changedFiles`, sorted by path, with each file's bytes as text. */
export const changes = (location, before) =>
  changedFiles(location, before)
    .map(([path, value]) => [path, Buffer.isBuffer(value) ? value.toString() : value])
    .sort(([left], [right]) => left.localeCompare(right))

/** A tree's contents as `[relative path, kind, file text or link target]`, for comparing whole states. */
export const describe = (root) =>
  [...snapshot(root)]
    .map(([path, entry]) => [
      relative(root, path),
      entry.kind,
      entry.kind === 'file' ? entry.bytes.toString() : (entry.target ?? ''),
    ])
    .sort(([left], [right]) => left.localeCompare(right))
/** Each failure control owns a fresh report and observes whether the candidate was invoked. */
export function withPairedReports(body) {
  return withTemporary(root => {
    const reports = join(root, 'reports'), report = join(reports, 'vitest-dedup.json')
    mkdirSync(reports); writeFileSync(report, 'original')
    const state = { candidateRan: false }
    const candidate = () => { state.candidateRan = true; return run() }
    const sealed = join(reports, 'sealed')
    const seal = () => {
      mkdirSync(sealed); writeFileSync(join(sealed, 'inner.json'), 'x'); chmodSync(sealed, 0o500)
      return run()
    }
    return body({ root, reports, report, state, candidate, sealed, seal })
  })
}
