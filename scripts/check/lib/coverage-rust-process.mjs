import { spawnSync } from 'node:child_process'
import { readFileSync, writeFileSync } from 'node:fs'
import { targetReportingEnv } from './coverage-platform.mjs'

/** Run instrumented tests and retain both streams before validating their recorded outcome. */
export function runRustCoverage(root, reportPath, logPath) {
  const run = spawnSync(
    'cargo',
    ['llvm-cov', '--all-features', '--workspace', '--locked', '--summary-only', '--json', '--output-path', reportPath],
    { cwd: root, env: targetReportingEnv(), encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'], maxBuffer: 256 * 1024 * 1024 },
  )
  const log = `${run.stdout ?? ''}${run.stderr ?? ''}`
  writeFileSync(logPath, log)
  requireSuccessfulRun(run, log)
  return log
}

/** Preserve startup-error precedence and the producer's exit-status or signal diagnostic. */
function failureReason(run) {
  return run.error ? `failed to start: ${run.error.message}` : `exited ${run.status ?? run.signal}`
}

/** Reject failed measurements after retaining the full log, printing only the bounded tail. */
function requireSuccessfulRun(run, log) {
  if (!run.error && run.status === 0) return
  console.error(log.split('\n').slice(-100).join('\n'))
  throw new Error(
    `cargo llvm-cov ${failureReason(run)}. ` +
      'Last 100 lines above. Install it with `cargo install cargo-llvm-cov` if it is missing.',
  )
}

/** Read report bytes only when requested; schema and coverage checks remain separate. */
export function readRustCoverageReport(reportPath) {
  try {
    return JSON.parse(readFileSync(reportPath, 'utf8'))
  } catch (error) {
    throw new Error(
      `cargo llvm-cov produced no parseable report at ${reportPath} (${error.message}). ` +
        'A missing report is a failed measurement, never 0% coverage.',
    )
  }
}
