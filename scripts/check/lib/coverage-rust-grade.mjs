import { checkCoverageFloor } from './coverage-floor.mjs'
import { pad, pct } from './coverage-format.mjs'

/** Retain missing count fields as visible uncertainty in the existing module table. */
const coveredLines = (summary) => `${summary.lines?.covered}/${summary.lines?.count}`

/** Grade and print one configured module before advancing to the next report entry. */
function reportModule(failures, { module, floor, summary }) {
  if (!summary) {
    failures.push(
      `rust: module "${module}" carries a coverage floor but does not appear in the report. ` +
        'A module vanishing from a coverage report looks exactly like a module that is fine.',
    )
    return
  }
  const percentage = summary.lines?.percent
  const ok = checkCoverageFloor(failures, `rust ${module}`, { measured: percentage, floor })
  console.log(
    `  ${ok ? ' ' : '!'}${pad(pct(percentage), 6)} ${pad(String(floor), 7)} ` +
      `${pad(coveredLines(summary), 14)}  ${module}`,
  )
}

/** A measured production module must not arrive without a recorded floor. */
function checkUnbudgetedModules(failures, { measured, modules }) {
  for (const module of measured.keys()) {
    if (!(module in modules)) {
      failures.push(
        `rust: "${module}" is in the coverage report but has no floor in RUST_MODULES. ` +
          'Add it with its measured value so it cannot regress unnoticed.',
      )
    }
  }
}

/** Report validated Rust measurements with both population checks and the shared floor proof. */
export function reportRustModules(failures, { measured, modules }) {
  console.log('\nrust coverage, per module (llvm-cov line coverage)')
  console.log('   line%   floor   covered/lines  module')
  for (const [module, floor] of Object.entries(modules)) {
    reportModule(failures, { module, floor, summary: measured.get(module) })
  }
  checkUnbudgetedModules(failures, { measured, modules })
}

/** Grade each configured total through its trusted selector before printing its existing row. */
export function reportRustTotals(failures, { totals, policy, target, ran }) {
  console.log('\nrust totals')
  for (const { kind, floor, read } of policy) {
    const percentage = read(totals)
    checkCoverageFloor(failures, `rust total ${kind}`, { measured: percentage, floor })
    console.log(
      `  ${pad(pct(percentage), 6)}% ${kind} (floor ${floor}%, target ${target}%)`,
    )
  }
  console.log(`  ${ran} tests executed`)
}
