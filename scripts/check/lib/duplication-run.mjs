import { mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, sep } from 'node:path'
import { stage } from './duplication-stage.mjs'
import { measure, resolveJscpd } from './duplication-measure.mjs'
import { MIN_LINES, MIN_TOKENS, TARGET_PERCENTAGE, THRESHOLDS, SCOPES, measurementFloorViolations } from './duplication-scope.mjs'
const JSCPD_VERSION = '4.0.5'

const pad = (value, width) => String(value).padStart(width)

/** The files with duplicated lines, most-duplicated first, capped at five. */
function worstFiles(measured) {
  return Object.entries(measured.sources)
    .filter(([, file]) => file.duplicatedLines > 0)
    .sort((a, b) => b[1].duplicatedLines - a[1].duplicatedLines)
    .slice(0, 5)
}

/** Renders a jscpd clone endpoint at its real source line, undoing the mirror's compaction. */
function describe(endpoint, scopeStaged) {
  const path = endpoint.name.replace(/^\.[\\/]/, '')
  const file = scopeStaged.get(path) ?? scopeStaged.get(path.split('/').join(sep))
  const map = (line) => file?.lineMap[line - 1] ?? line
  return `${path}:${map(endpoint.start)}-${map(endpoint.end)}`
}

/** Measure each owned scope and fail if its inventory or duplication ratchet regresses. */
export function main(root) {
  const jscpd = resolveJscpd()
  const stageRoot = mkdtempSync(join(tmpdir(), 'vitest-dedup-jscpd-'))
  const failures = []
  const rows = []

  try {
    const { staged, adjacencyJoins, belowMinLines } = stage(stageRoot, root)

    console.log(
      `jscpd ${JSCPD_VERSION} via ${jscpd.command}, --min-tokens ${MIN_TOKENS} ` +
        `--min-lines ${MIN_LINES}. Target for every scope: ${TARGET_PERCENTAGE.toFixed(2)}%.`,
    )
    console.log(
      `Rust test-module removal created ${adjacencyJoins} newly-adjacent production boundary/ies ` +
        "(each one a place a clone could be manufactured; see this script's header), and left " +
        `${belowMinLines} line(s) in halves too short for --min-lines ${MIN_LINES} to reach.\n`,
    )

    for (const scope of SCOPES) {
      const scopeStaged = staged.get(scope.id)
      const measured = measure(jscpd, scope, stageRoot, join(stageRoot, `${scope.id}.log`))
      assess(scope, scopeStaged, measured, failures)
      rows.push({ scope, measured, percentage: measured.total.percentage, threshold: THRESHOLDS[scope.id] })
    }

    printRows(rows)
  } finally {
    rmSync(stageRoot, { recursive: true, force: true })
  }

  if (failures.length > 0) {
    console.error('\nFAIL: duplication gate')
    for (const failure of failures) console.error(`  ${failure}`)
    process.exit(1)
  }
  console.log('\nok: every scope measured, and none is worse than its recorded threshold.')
}

/** Accumulate scope measurement and duplication failures. */
function assess(scope, scopeStaged, measured, failures) {
  const problems = measurementFloorViolations(scope, scopeStaged, measured)
  for (const problem of problems) failures.push(`scope "${scope.id}": ${problem}`)

  const threshold = THRESHOLDS[scope.id]
  if (threshold === undefined) {
    failures.push(`scope "${scope.id}" has no recorded threshold in THRESHOLDS`)
  }
  const percentage = measured.total.percentage

  if (threshold !== undefined && percentage > threshold) {
    failures.push(
      `scope "${scope.id}": duplication is ${percentage.toFixed(2)}%, above the recorded ` +
        `${threshold.toFixed(2)}%. Duplication got worse. Either remove the duplication or, ` +
        'if the increase is justified, raise THRESHOLDS with the reason in the commit message.',
    )
    const worst = worstFiles(measured)
    for (const [path, file] of worst) {
      failures.push(
        `  ${path}: ${file.duplicatedLines} duplicated line(s) in ${file.clones} clone(s)`,
      )
    }
    for (const clone of measured.clones.slice(0, 3)) {
      const first = describe(clone.firstFile, scopeStaged)
      const second = describe(clone.secondFile, scopeStaged)
      failures.push(`  clone (${clone.lines} lines): ${first} <-> ${second}`)
    }
  }
}

/** Print measured populations alongside their independent ratchets. */
function printRows(rows) {
  console.log('scope          files    lines    dup lines   clones   %      threshold')
  for (const row of rows) {
    console.log(
      `${row.scope.id.padEnd(14)} ${pad(row.measured.total.sources, 5)} ${pad(row.measured.total.lines, 8)} ` +
        `${pad(row.measured.total.duplicatedLines, 12)} ${pad(row.measured.total.clones, 8)} ` +
        `${pad(row.percentage.toFixed(2), 6)} ${pad((row.threshold ?? 0).toFixed(2), 10)}  ${row.scope.what}`,
    )
  }

  console.log('\nworst production files (the de-duplication work, in order):')
  for (const scopeId of ['rust', 'js']) {
    const row = rows.find((candidate) => candidate.scope.id === scopeId)
    const worst = worstFiles(row.measured)
    for (const [path, file] of worst) {
      console.log(
        `  ${scopeId.padEnd(5)} ${pad(file.duplicatedLines, 4)} dup line(s) ` +
          `${pad(file.percentage.toFixed(1), 5)}%  ${path}`,
      )
    }
  }
}
