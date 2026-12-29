#!/usr/bin/env node
// Collection oracle: what real Vitest collects from the owned corpus, against what the analyzer
// extracts from it.
//
// Every expectation in the corpus gates is written by hand from our model of Vitest. This gate asks
// Vitest instead. Each fixture directory and recall case is collected by the pinned Vitest through
// `lib/collection-probe-runner.mjs` (describe callbacks run, test and hook bodies do not) and
// analyzed with `--emit-test-fingerprints`; `lib/collection-oracle.mjs` compares test titles and
// hook declaration sites. A disagreement is something Vitest collected that the analyzer never
// read, or something the analyzer recorded that Vitest never registers.
//
// The same collection checks the registration sites: every test and suite Vitest collected must
// have a site of its kind on the line Vitest places it on (`lib/collection-oracle.mjs`'s
// `compareSites`). Sites that registered nothing Vitest collected are counted, not failed: those
// are what the exclusion reasons are for. A test whose title the analyzer did not prove is counted
// rather than compared by title.
//
// Owned cases under `fixtures/oracle/` run the same comparisons against their own `expected.json`
// (`lib/oracle-cases.mjs`).
//
// Known disagreements are listed in `collection-oracle-known.json`, each with its reason. The gate
// fails on a disagreement that is not listed, and on a listed one that no longer occurs: a change
// that fixes one deletes its entry in the same commit.
//
// Not compared, and counted per bucket: files Vitest cannot collect (corpus code is deliberately
// incomplete; a fixture may use a global its config never declares), files whose collection read
// a stub of a missing module (`lib/collection-oracle-stubs.mjs`), files the analyzer excluded,
// files outside the analysis root, type tests and benchmarks. Agreement does not prove the
// analyzer right in general: Vitest reports one run in one environment.
//
// One assumption is made rather than checked: a missing module a file imports values from
// registers nothing when it loads. A stub cannot reproduce what the real module would do on load,
// so a file that imports one only for that (`import './x'`) is not compared; a file that imports
// named values is, as long as its collection reads none of them. Treating every stub load as a
// dependency instead halved the comparison on the owned corpus (374 files to 205).
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { basename, dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { isDeepStrictEqual } from 'node:util'
import { collectAnalyzer, collectBenchmarks, collectFreshWithVitest, collectWithVitest, compareDirectory, compareSites, declaredMajor, installedMajor, matchKnown, oracleBinary } from './lib/collection-oracle.mjs'
import { expectedProblems, judgeCase, readCases } from './lib/oracle-cases.mjs'
import { cachedCollector } from './lib/oracle-vitest-cache.mjs'
import { runAnalyzerJsonl } from './lib/run-analyzer.mjs'

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '..', '..')
// What Vitest collected is reused while nothing it reads has changed; see `lib/oracle-vitest-cache.mjs`.
const vitestCache = cachedCollector(ROOT, collectWithVitest)
const KNOWN = join(ROOT, 'scripts', 'check', 'collection-oracle-known.json')
// The fixture directories the corpus gates analyze, plus `lookalikes` (Vitest must collect no
// test from them either). Every recall case is added from its manifest.
const FIXTURE_DIRS = [
  'fixtures/duplicates', 'fixtures/observed', 'fixtures/near', 'fixtures/mixed', 'fixtures/hooks',
  'fixtures/each', 'fixtures/modifiers', 'fixtures/declarations', 'fixtures/edge',
  'fixtures/resolution', 'fixtures/fixtures', 'fixtures/discovery', 'fixtures/lookalikes',
]

// Floors on work performed, set to what the corpus measured when the gate landed. A gate that
// compared nothing, because the probe stopped loading or every file fell into a bucket, must fail
// rather than report agreement. Raise them when the corpus grows.
const MIN_FILES_COMPARED = 374
const MIN_TESTS_COMPARED = 842
const MIN_HOOK_SITES_COMPARED = 95
// Benchmarks Vitest 4 collected from the cases that declare it.
const MIN_BENCHMARKS_COMPARED = 24
// The same floor for the registration sites, which are compared with the
// line Vitest places each collected test and suite on.
const MIN_SITE_FILES_COMPARED = 546
const MIN_SITE_TASKS_COMPARED = 1465

// What the probe must report for the self-check directories, checked before anything is compared:
// hooks that do not register (`if (false)`, after `return`), one registered per loop iteration,
// `test.beforeEach`, a helper's hook at the helper's own line, and every way a file can read a stub
// (by name, whole, for its side effects, through a re-export of `then` in a module or a fixture's own
// package, or by sharing one load under `isolate: false`).
const SELF_CHECK = {
  'scripts/check/collection-oracle-self-check': {
    'hooks.test.ts': {
      tests: ['conditional > a', 'loop > b', 'member call > c', 'after return > d', 'helper > e'],
      hooks: ['afterEach@hooks.test.ts:11', 'afterEach@hooks.test.ts:11', 'beforeEach@hooks.test.ts:16', 'beforeEach@hook-helper.ts:4'],
      stubReads: [],
    },
    'stub-body.test.ts': { tests: ['adds'], hooks: [], stubReads: [] },
    'stub-namespace.test.ts': { tests: ['always'], hooks: [], stubReads: ['./missing-module#*'] },
    'stub-namespace-comment.test.ts': { tests: ['always'], hooks: [], stubReads: ['./missing-module#*'] },
    'stub-read.test.ts': { tests: ['reads a stub while collecting > always'], hooks: [], stubReads: ['./missing-module#enabled'] },
    'stub-side-effect.test.ts': { tests: ['always'], hooks: [], stubReads: ['./missing-module#*'] },
    'stub-then.test.ts': { tests: ['always'], hooks: [], stubReads: ['./missing-module#then'] },
    'stub-then-package.test.ts': { tests: ['always'], hooks: [], stubReads: ['./missing-module#then'] },
    'stub-then-reexport.test.ts': { tests: ['always'], hooks: [], stubReads: ['./missing-module#then'] },
  },
}
// Without isolation a later file inherits every stub read made earlier in its worker, so which reads
// a file lists depends on collection order; what must hold is that every file counts as reading one.
const SHARED_SELF_CHECK = {
  'scripts/check/collection-oracle-self-check-shared': {
    'first.test.ts': { tests: ['first'], hooks: [], readsStub: true },
    'second.test.ts': { tests: ['second'], hooks: [], readsStub: true },
  },
  'scripts/check/collection-oracle-self-check-shared-named': {
    'fourth.test.ts': { tests: ['fourth'], hooks: [], readsStub: true },
    'third.test.ts': { tests: ['third'], hooks: [], readsStub: true },
  },
}

/**
 * The probe's report on the self-check directories, as failure messages (none when it matches).
 * @param {(dir: string) => Promise<Map<string, object>>} collectVitest Collection in gate order.
 * @returns {Promise<string[]>} Mismatches against the self-check expectations.
 */
async function selfCheck(collectVitest) {
  const checks = [
    ...Object.entries(SELF_CHECK).map(([dir, want]) => [dir, want, (file) => ({ tests: file.tests, hooks: file.hooks, stubReads: file.stubReads })]),
    ...Object.entries(SHARED_SELF_CHECK).map(([dir, want]) => [dir, want, (file) => ({ tests: file.tests, hooks: file.hooks, readsStub: file.stubReads.length > 0 })]),
  ]
  const failures = []
  for (const [dir, want, view] of checks) {
    const records = await collectVitest(dir)
    const actual = Object.fromEntries([...records].map(([path, file]) => [path, view(file)]))
    if (!isDeepStrictEqual(actual, want)) failures.push(`probe self-check ${dir}: expected ${JSON.stringify(want)}\n    got ${JSON.stringify(actual)}`)
  }
  return failures
}

/**
 * Runs the owned cases under `fixtures/oracle/`, each against its own `expected.json`.
 *
 * @param {string} binary The analyzer binary.
 * @param {ReturnType<typeof readCases>} owned Cases and manifest validation results.
 * @param {(dir: string) => Promise<Map<string, object>>} collectVitest Collection in gate order.
 * @returns {Promise<{failures: string[], held: string[], dirs: number, files: number}>} Case outcomes.
 */
async function runCases(binary, { cases, problems }, collectVitest) {
  const totals = { failures: [...problems], held: [], dirs: cases.length, files: 0 }
  for (const oracleCase of cases) {
    const vitest = await collectVitest(oracleCase.dir)
    const { judged } = measureCase(binary, oracleCase, vitest)
    totals.failures.push(...judged.failures)
    totals.held.push(...judged.held)
    totals.files += judged.files
  }
  if (totals.files === 0) totals.failures.push(`no case file was compared under fixtures/oracle/; a gate that measured nothing fails`)
  return totals
}

/** Judge a single case and keep the title inventory for strict positive controls. */
function measureCase(binary, oracleCase, vitest) {
  const { dir, expected } = oracleCase
  const pinTestExclusions = Object.values(expected.files).some(entry => entry.testExclusions !== undefined)
  const { titles, sites, exclusions, testExclusions } = collectAnalyzer(binary, ROOT, dir, { pinTestExclusions })
  const judged = judgeCase(oracleCase, {
    vitest,
    located: compareSites(vitest, sites),
    titles: compareDirectory(vitest, titles),
    sites,
    exclusions,
    testExclusions,
  })
  return { judged, titles }
}

const NK2_SOURCE = join(ROOT, 'fixtures', 'oracle', 'stored-builder-routes')
const CAPTURES = ['plain', 'sequence']
const PRESERVING_ROUTES = ['control', 'unrelated-object', 'neutral-import']
const NK2_ROUTES = ['assigned', 'project-namespace', 'dynamic-import', ...PRESERVING_ROUTES]
const DIRECT_TITLES = ['direct left', 'direct right']

/** Copy the selected stored-builder files and project their existing pins. */
function copyNk2Case(dir) {
  const manifest = JSON.parse(readFileSync(join(NK2_SOURCE, 'expected.json'), 'utf8'))
  const problems = expectedProblems(manifest, 'stored-builder-routes')
  if (problems.length) throw new Error(problems.join('\n'))
  const paths = CAPTURES.flatMap(form => NK2_ROUTES.map(route => `${form}--${route}.test.ts`))
  const files = Object.fromEntries(paths.map(path => {
    const entry = manifest.files[path]
    if (!entry || ![2, 3].includes(entry.tasks)) throw new Error(`Missing collection pin for ${path}`)
    return [path, entry]
  }))
  for (const path of [...paths, 'project-reexport.ts', 'neutral.ts']) {
    copyFileSync(join(NK2_SOURCE, path), join(dir, path))
  }
  const expected = {
    files,
    knownSites: manifest.knownSites?.filter(({ path }) => Object.hasOwn(files, path)),
    knownTitles: manifest.knownTitles?.filter(({ path }) => Object.hasOwn(files, path)),
    blindUnderCurrent: (manifest.blindUnderCurrent ?? []).filter(path => Object.hasOwn(files, path)),
  }
  return { dir, expected }
}

/** Move the write from after the stored call to immediately before it. */
function writeNk2TimingControls(dir) {
  const call = "run('stored', () => expect(1).toBe(1))"
  const write = 'test.extend = () => () => {}'
  const anchor = `${call}\n\n${write}`
  return Object.fromEntries(CAPTURES.map(form => {
    const original = readFileSync(join(NK2_SOURCE, `${form}--after-call.test.ts`), 'utf8').replaceAll('\r\n', '\n')
    if (original.split(anchor).length !== 2) throw new Error(`Expected one ${form} capture timing anchor`)
    const path = `${form}--after-capture.test.ts`
    writeFileSync(join(dir, path), original.replace(anchor, `${write}\n\n${call}`))
    return [path, { tasks: 3 }]
  }))
}

/** Collect the requested files and verify the direct pair and stored registration. */
function collectNk2(dir, files) {
  const observed = collectWithVitest(ROOT, dir)
  if (observed.size !== Object.keys(files).length) throw new Error(`Unexpected file count in ${basename(dir)}`)
  for (const [path, { tasks }] of Object.entries(files)) {
    const file = observed.get(path)
    if (!file || file.unprobed || file.overlapping || file.stubReads.length || file.collectErrors.length ||
      file.registrationCount !== file.suiteHookCount || file.unlocatedRegistrations > 0) {
      throw new Error(`${path}: no trusted Vitest collection`)
    }
    if (file.tasks.length !== tasks) throw new Error(`${path}: expected ${tasks} tasks, collected ${file.tasks.length}`)
    const titles = tasks === 3 ? ['stored', ...DIRECT_TITLES] : DIRECT_TITLES
    if (!isDeepStrictEqual(file.tests, titles)) throw new Error(`${path}: collected titles ${JSON.stringify(file.tests)}`)
  }
  return observed
}

/** Find where the analyzer reports the same-file independent duplicate pair. */
function nk2Duplicates(binary, dir) {
  const argumentsForAnalyzer = [dir, '--vitest-major', String(installedMajor(ROOT))]
  const { records } = runAnalyzerJsonl(binary, argumentsForAnalyzer, {}, { timeoutMs: 30_000 })
  return new Set(records.flatMap(record => {
    if (record.type !== 'finding' || record.rule !== 'duplicate-test' || record.locations?.length !== 2) return []
    const [left, right] = record.locations.map(({ path }) => basename(path))
    return left === right && DIRECT_TITLES.every(title => record.titles?.includes(title)) ? [left] : []
  }))
}

/** Judge the selected pins and require the independent duplicate in the eligible cases. */
function measureNk2(binary, pinned, timing) {
  const oracleCase = copyNk2Case(pinned)
  const { expected } = oracleCase
  const timingFiles = writeNk2TimingControls(timing)
  const vitest = collectNk2(pinned, expected.files)
  const timingVitest = collectNk2(timing, timingFiles)
  const { judged, titles } = measureCase(binary, oracleCase, vitest)
  const failures = judged.failures.map(failure => failure.replace(pinned, 'stored-builder-routes'))
  for (const form of CAPTURES) {
    for (const route of PRESERVING_ROUTES) {
      const path = `${form}--${route}.test.ts`
      if (!isDeepStrictEqual(titles.tests.get(path), vitest.get(path).tests)) {
        failures.push(`${path}: the analyzer did not retain all three proved titles`)
      }
    }
  }
  const duplicates = new Set([...nk2Duplicates(binary, pinned), ...nk2Duplicates(binary, timing)])
  const allFiles = new Map([...vitest, ...timingVitest])
  for (const path of allFiles.keys()) {
    if (expected.blindUnderCurrent.includes(path)) {
      if (duplicates.has(path)) failures.push(`${path}: the pinned blind case now reports the direct duplicate`)
    } else if (!duplicates.has(path)) {
      failures.push(`${path}: the direct duplicate finding is missing`)
    }
  }
  const tasks = [...allFiles.values()].reduce((count, file) => count + file.tasks.length, 0)
  console.log(`Vitest ${installedMajor(ROOT)} collected ${tasks} tests in ${allFiles.size} files. Direct duplicate found in ${duplicates.size}/${allFiles.size}.`)
  for (const path of expected.blindUnderCurrent) console.log(`HELD ${path}: pinned blind case`)
  for (const failure of failures) console.error(`FAIL ${failure}`)
  return failures.length ? 1 : 0
}

/** Run only the manually selected stored-builder replay in a temporary project. */
function runNk2(args) {
  if (args.length !== 1) {
    console.error('Usage: node scripts/check/check-collection-oracle.mjs --nk2 <analyzer-binary>')
    return 2
  }
  const binary = oracleBinary(ROOT, resolve(args[0]))
  if (!binary) return 2
  const work = realpathSync(mkdtempSync(join(tmpdir(), 'vitest-dedup-nk2-')))
  try {
    symlinkSync(join(ROOT, 'node_modules'), join(work, 'node_modules'), process.platform === 'win32' ? 'junction' : 'dir')
    const pinned = join(work, 'pinned')
    const timing = join(work, 'timing')
    mkdirSync(pinned)
    mkdirSync(timing)
    return measureNk2(binary, pinned, timing)
  } catch (error) {
    console.error(`FAIL ${error.message}`)
    return 2
  } finally {
    rmSync(work, { recursive: true, force: true })
  }
}

/** Collects every directory with Vitest and the analyzer, compares them, and returns the exit code. */
async function main() {
  if (process.argv[2] === '--nk2') return runNk2(process.argv.slice(3))
  const binary = oracleBinary(ROOT, process.argv[2])
  if (binary === null) return 2
  const manifest = JSON.parse(readFileSync(join(ROOT, 'fixtures', 'recall', 'manifest.json'), 'utf8'))
  const dirs = [...FIXTURE_DIRS, ...manifest.cases.map((c) => `fixtures/recall/${c.path}`)]
  const owned = readCases(ROOT)
  const fresh = vitestCache.stats.enabled ? null : collectFreshWithVitest(ROOT, [
    ...dirs, ...Object.keys(SELF_CHECK), ...Object.keys(SHARED_SELF_CHECK), ...owned.cases.map(({ dir }) => dir),
  ])
  /** Read the next directory's Vitest records through the cache or the fresh collection schedule. */
  const collectVitest = async dir => {
    if (!fresh) return vitestCache.collect(ROOT, dir)
    const { value } = await fresh.next()
    if (value?.[0] !== dir) throw new Error(`Missing Vitest collection for ${dir}`)
    return value[1]
  }
  try {
    return await compareCollections(binary, dirs, owned, collectVitest)
  } finally {
    await fresh?.return()
  }
}

/**
 * Compare all measured inputs and enforce the oracle's known lists and floors.
 * @param {string} binary The analyzer binary.
 * @param {string[]} dirs Fixture and recall directories.
 * @param {ReturnType<typeof readCases>} owned Owned cases and manifest validation results.
 * @param {(dir: string) => Promise<Map<string, object>>} collectVitest Collection in gate order.
 * @returns {Promise<number>} Gate exit status.
 */
async function compareCollections(binary, dirs, owned, collectVitest) {
  const known = JSON.parse(readFileSync(KNOWN, 'utf8')).disagreements

  const totals = { files: 0, tests: 0, unproven: 0, hooks: 0, benchmarks: 0, siteFiles: 0, tasks: 0, sites: 0, unexecuted: 0 }
  const knownSites = JSON.parse(readFileSync(KNOWN, 'utf8')).siteDisagreements ?? []
  const foundSites = []
  // Every file not compared, per bucket, with what kept it out (Vitest's first collection error,
  // the first stub read): listed when a floor fails, because a smaller comparison is otherwise
  // reported only as a lower count.
  const buckets = new Map()
  const probeErrors = []
  const found = []
  for (const dir of dirs) {
    const vitest = await collectVitest(dir)
    const analyzer = collectAnalyzer(binary, ROOT, dir)
    const located = compareSites(vitest, analyzer.sites)
    totals.siteFiles += located.compared.length
    totals.tasks += located.tasksCompared
    totals.sites += located.sites
    totals.unexecuted += located.unexecuted
    foundSites.push(...located.disagreements.map((d) => ({ dir, ...d })))
    const declared = declaredMajor(resolve(ROOT, dir))
    const otherMajor = declared !== null && declared !== installedMajor(ROOT)
    const result = compareDirectory(vitest, analyzer.titles, collectBenchmarks(ROOT, dir), { otherMajor })
    totals.files += result.compared.length
    totals.tests += result.testsCompared
    totals.unproven += result.testsUnproven
    totals.hooks += result.hooksCompared
    totals.benchmarks += result.benchmarksCompared
    for (const [bucket, entries] of result.skipped) {
      if (!buckets.has(bucket)) buckets.set(bucket, [])
      buckets.get(bucket).push(...entries.map((entry) => ({ dir, ...entry })))
      if (bucket === 'probe-error') probeErrors.push(...entries.map((e) => `${dir}/${e.path}`))
    }
    found.push(...result.disagreements.map((d) => ({ dir, ...d })))
  }

  const selfCheckFailures = await selfCheck(collectVitest)
  const cases = await runCases(binary, owned, collectVitest)
  const { unlisted, stale } = matchKnown(found, known)
  const sitesMatched = matchKnown(foundSites, knownSites)

  console.log(
    `collection oracle: ${dirs.length} directories, ${totals.files} files compared, ` +
      `${totals.tests} tests (${totals.unproven} with an unproven title not compared), ` +
      `${totals.hooks} hook sites, ${totals.benchmarks} benchmarks (Vitest 4); ${found.length} disagreements ` +
      `(${found.length - unlisted.length} known)`,
  )
  console.log(`  not compared: ${[...buckets].map(([bucket, entries]) => `${bucket} ${entries.length}`).join(', ')}`)
  console.log(
    `  sites: ${totals.siteFiles} files, ${totals.tasks} collected tests and suites, ` +
      `${foundSites.length} without a site (${foundSites.length - sitesMatched.unlisted.length} known); ` +
      `${totals.unexecuted} of ${totals.sites} sites registered nothing Vitest collected`,
  )

  console.log(`  oracle cases: ${cases.dirs} directories, ${cases.files} files compared, ${cases.held.length} held`)
  const { hits, misses, enabled, offReason } = vitestCache.stats
  console.log(`  Vitest collections: ${enabled ? `${hits} reused, ${misses} collected` : 'cache off, all collected'}${offReason ? ` (cache: ${offReason})` : ''}`)
  for (const line of cases.held) console.log(`    held: ${line}`)

  const failures = [...selfCheckFailures, ...cases.failures]
  if (probeErrors.length > 0) failures.push(`probe errors (the probe and the collected suites disagree):\n    ${probeErrors.join('\n    ')}`)
  for (const d of unlisted) failures.push(`new disagreement: ${d.dir}/${d.path}: ${d.kind} ${JSON.stringify(d.item)}`)
  for (const d of stale) {
    failures.push(`listed disagreement no longer occurs (delete it from collection-oracle-known.json): ${d.dir}/${d.path}: ${d.kind} ${JSON.stringify(d.item)}`)
  }
  for (const d of sitesMatched.unlisted) failures.push(`new site disagreement: ${d.dir}/${d.path}: ${d.kind} ${d.item}`)
  for (const d of sitesMatched.stale) {
    failures.push(`listed site disagreement no longer occurs (delete it from collection-oracle-known.json): ${d.dir}/${d.path}: ${d.kind} ${d.item}`)
  }
  if (totals.siteFiles < MIN_SITE_FILES_COMPARED) failures.push(`compared sites in ${totals.siteFiles} files, floor is ${MIN_SITE_FILES_COMPARED}`)
  if (totals.tasks < MIN_SITE_TASKS_COMPARED) failures.push(`compared ${totals.tasks} collected tests and suites with sites, floor is ${MIN_SITE_TASKS_COMPARED}`)
  if (totals.files < MIN_FILES_COMPARED) failures.push(`compared ${totals.files} files, floor is ${MIN_FILES_COMPARED}`)
  if (totals.tests < MIN_TESTS_COMPARED) failures.push(`compared ${totals.tests} tests, floor is ${MIN_TESTS_COMPARED}`)
  if (totals.hooks < MIN_HOOK_SITES_COMPARED) failures.push(`compared ${totals.hooks} hook sites, floor is ${MIN_HOOK_SITES_COMPARED}`)
  if (totals.benchmarks < MIN_BENCHMARKS_COMPARED) failures.push(`compared ${totals.benchmarks} benchmarks, floor is ${MIN_BENCHMARKS_COMPARED}`)
  for (const failure of failures) console.error(`FAIL: ${failure}`)
  const belowFloor = totals.files < MIN_FILES_COMPARED || totals.tests < MIN_TESTS_COMPARED || totals.hooks < MIN_HOOK_SITES_COMPARED
  if (belowFloor) {
    console.error('Files not compared, by bucket:')
    for (const [bucket, entries] of buckets) {
      for (const { dir, path, detail } of entries) console.error(`  ${bucket}: ${dir}/${path}${detail ? ` -- ${detail}` : ''}`)
    }
  }
  return failures.length === 0 ? 0 : 1
}

process.exitCode = await main()
