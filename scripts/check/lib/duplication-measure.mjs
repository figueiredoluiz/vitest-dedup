import { execFileSync } from 'node:child_process'
import { readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { MIN_LINES, MIN_TOKENS } from './duplication-scope.mjs'

const JSCPD_VERSION = '4.0.5'
const MAX_LINES = 1_000_000
const MAX_SIZE = '50mb'

/** Resolves a jscpd command whose version is exactly `JSCPD_VERSION`. */
export function resolveJscpd(attempts = [
    { command: 'jscpd', argv: [] },
    { command: 'npx', argv: ['--yes', `jscpd@${JSCPD_VERSION}`] },
  ]) {
  for (const attempt of attempts) {
    let version
    try {
      version = execFileSync(attempt.command, [...attempt.argv, '--version'], {
        encoding: 'utf8',
        stdio: ['ignore', 'pipe', 'ignore'],
      }).trim()
    } catch {
      continue
    }
    if (version === JSCPD_VERSION) return attempt
  }
  throw new Error(
    `could not obtain jscpd ${JSCPD_VERSION}. Install it (npm i -g jscpd@${JSCPD_VERSION}) or ` +
      'make npx able to fetch it. The version is pinned on purpose: an unpinned tokenizer would ' +
      "drift this gate's thresholds on its own.",
  )
}

/**
 * Runs jscpd over one staged scope and returns its statistics and clones.
 *
 * Failing to produce a parseable report is an error. That is the work-performed floor again: the
 * alternative --
 * treating a missing or empty report as "no duplication found" -- is how a gate reports 0.00% over
 * nothing.
 */
export function measure(jscpd, scope, stageRoot, logPath) {
  const cwd = join(stageRoot, scope.id)
  const outputDir = join(stageRoot, 'reports', scope.id)
  const argv = [
    ...jscpd.argv,
    '.',
    '--min-tokens',
    String(MIN_TOKENS),
    '--min-lines',
    String(MIN_LINES),
    '--max-lines',
    String(MAX_LINES),
    '--max-size',
    MAX_SIZE,
    '--format',
    scope.format,
    '--formats-exts',
    'javascript:js,mjs,cjs;rust:rs',
    '--reporters',
    'json',
    '--output',
    outputDir,
    '--silent',
  ]
  let log = ''
  try {
    log = execFileSync(jscpd.command, argv, { cwd, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] })
  } catch (error) {
    log = `${error.stdout ?? ''}${error.stderr ?? ''}`
    writeFileSync(logPath, log)
    throw new Error(
      `jscpd exited ${error.status} for scope "${scope.id}"; last lines of ${logPath}:\n` +
        log.split('\n').slice(-20).join('\n'),
    )
  }
  writeFileSync(logPath, log)

  const reportPath = join(outputDir, 'jscpd-report.json')
  let report
  try {
    report = JSON.parse(readFileSync(reportPath, 'utf8'))
  } catch (error) {
    throw new Error(
      `scope "${scope.id}": jscpd produced no parseable report at ${reportPath} (${error.message}). ` +
        'A missing report is a failed measurement, never 0% duplication.',
    )
  }
  return validateReport(report, scope)
}


/** Reject absent, negative or inconsistent totals before comparing any floors. */
function validateReport(report, scope) {
  const statistics = report.statistics?.formats?.[scope.format]
  if (!statistics || !statistics.total) {
    throw new Error(
      `scope "${scope.id}": jscpd reported no statistics for format "${scope.format}". ` +
        'It matched no file it was willing to tokenize, which is a failed measurement, not 0%.',
    )
  }
  // Type before floor. `measurementFloorViolations` asks `total.lines <= 0` and `main` asks
  // `percentage > threshold`; against `undefined` both are false, so a jscpd release that renamed
  // a totals field would sail through every floor and get its number recorded as the new ratchet.
  // Validated here, once, because this is the only place the totals enter the gate.
  // `Number.isFinite` alone is too weak to be a validation here: it accepts `-1`, and a
  // `percentage` of -1 clears every threshold comparison, so an invalid report would produce a
  // *passing* gate and then be recorded as the ratchet. Counts must be non-negative integers and
  // a percentage must be a real percentage; anything else is a failed measurement, not a result.
  validateCounts(statistics.total, scope)
  const percentage = statistics.total.percentage
  if (!Number.isFinite(percentage) || percentage < 0 || percentage > 100) {
    throw new Error(
      `scope "${scope.id}": jscpd's total \`percentage\` is not within 0..100 ` +
        `(got ${JSON.stringify(percentage)}). A negative percentage would clear every threshold ` +
        'in this gate, so it is rejected rather than compared.',
    )
  }
  if (statistics.total.duplicatedLines > statistics.total.lines) {
    throw new Error(
      `scope "${scope.id}": jscpd reports ${statistics.total.duplicatedLines} duplicated line(s) ` +
        `out of ${statistics.total.lines} total, which cannot both be true.`,
    )
  }
  return { total: statistics.total, sources: statistics.sources ?? {}, clones: report.duplicates ?? [] }
}

/** Counts must be integers before any arithmetic can validate their relationships. */
function validateCounts(total, scope) {
  const counts = ['lines', 'tokens', 'sources', 'duplicatedLines', 'clones']
  for (const field of counts) {
    const value = total[field]
    if (!Number.isInteger(value) || value < 0) {
      throw new Error(
        `scope "${scope.id}": jscpd's total \`${field}\` is not a non-negative integer ` +
          `(got ${JSON.stringify(value)}). This gate and jscpd ${JSCPD_VERSION} disagree about ` +
          'the report schema, which is a failed measurement rather than a result.',
      )
    }
  }
}
