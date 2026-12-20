import { checkCoverageFloor } from './coverage-floor.mjs'
import { pad, pct } from './coverage-format.mjs'

/** Report one configured module and return the measurement that contributes to the total. */
function reportJsModule(failures, { module, floor, entry }) {
  if (!entry) {
    failures.push(
      `js: module "${module}" carries a coverage floor but does not appear in the lcov ` +
        'report. A module that stopped being loaded looks exactly like a module that is fine.',
    )
    return
  }
  const ok = checkCoverageFloor(failures, `js ${module}`, { measured: entry.percent, floor })
  console.log(
    `  ${ok ? ' ' : '!'}${pad(pct(entry.percent), 6)} ${pad(String(floor), 7)} ` +
      `${pad(`${entry.hit}/${entry.found}`, 14)}  ${module}`,
  )
  return entry
}

/** Grade and print host-selected JavaScript modules, accumulating only the rows measured. */
export function reportJsModules(failures, { lcov, measured }) {
  console.log('\njs coverage, per module (node --experimental-test-coverage, line coverage)')
  console.log('   line%   floor   covered/lines  module')
  let found = 0
  let hit = 0
  for (const [module, floor] of Object.entries(measured)) {
    const entry = reportJsModule(failures, { module, floor, entry: lcov.get(module) })
    if (entry) {
      found += entry.found
      hit += entry.hit
    }
  }
  return { found, hit }
}

/** Grade and print the weighted JavaScript total and its measurement context. */
export function reportJsTotals(failures, { totals, floor, target, count, unmeasured, ran, files, deferred }) {
  const total = totals.found === 0 ? 0 : (100 * totals.hit) / totals.found
  checkCoverageFloor(failures, 'js total', { measured: total, floor })
  console.log('\njs totals')
  console.log(`  ${total.toFixed(2)}% line over the ${count} measured module(s) (floor ${floor}%, target ${target}%)`)
  console.log(
    `  ${unmeasured} production file(s) not measured at all, each with ` +
      'a recorded reason in JS_NOT_MEASURED',
  )
  console.log(`  ${ran} tests executed across ${files} file(s)`)
  for (const [module, deferredFloor] of Object.entries(deferred)) {
    console.log(`  ${module}: native coverage deferred to macOS CI (floor ${deferredFloor}%)`)
  }
}
