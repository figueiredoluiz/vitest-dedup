import assert from 'node:assert/strict'
import { execFileSync } from "node:child_process"
import { mkdirSync, mkdtempSync, realpathSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from 'node:os'
import { delimiter, dirname, join, resolve } from "node:path"

import { commands, hookCommands, main, quickCommands } from "../../../scripts/dev/verify.mjs"

import { fileURLToPath } from 'node:url'
import { fixtureGit, gitEnvironment } from './git.mjs'

/** Repository inputs resolve independently from the caller working directory. */
export const repoPath = (...parts) => resolve(fileURLToPath(new URL('../../../', import.meta.url)), ...parts)

export const oid = 'a'.repeat(40)

export const zero = '0'.repeat(40)

/**
 * Run a fixture Git command without a shell, capturing output and propagating errors.
 * @param {string} root Fixture repository directory.
 * @param {...string} args Git arguments.
 * @returns {string} Trimmed stdout.
 */
export const git = (root, ...args) => fixtureGit(root, args)

/**
 * Supply a committed temporary repository to a synchronous test and always remove it.
 * Fixture commits bypass hooks so they cannot invoke the developer's hook configuration.
 * @template T
 * @param {(root: string) => T} body Synchronous fixture test.
 * @returns {T} The test's result; errors propagate after cleanup.
 */
export function fixture(body) {
  const root = realpathSync(mkdtempSync(join(tmpdir(), 'dev-check-test-')))
  try {
    git(root, 'init', '--quiet')
    git(root, 'config', 'user.email', 'checks@example.invalid')
    git(root, 'config', 'user.name', 'Developer Checks')
    writeFileSync(join(root, 'source.txt'), 'committed\n')
    git(root, 'add', 'source.txt')
    git(root, '-c', 'core.hooksPath=/dev/null', 'commit', '--quiet', '-m', 'fixture')
    return body(root)
  } finally { rmSync(root, { recursive: true, force: true }) }
}

/** Run body with a fake gitleaks first on PATH, so hook tests do not need the installed scanner. */
export function withGitleaks(status, body) {
  const bin = mkdtempSync(join(tmpdir(), 'dev-check-gitleaks-'))
  try {
    writeFileSync(join(bin, 'gitleaks'), `#!/bin/sh\necho "fake gitleaks exit ${status}" >&2\nexit ${status}\n`, { mode: 0o755 })
    return body({ ...gitEnvironment(), PATH: `${bin}${delimiter}${process.env.PATH}` })
  } finally { rmSync(bin, { recursive: true, force: true }) }
}

/**
 * Stage a symlink blob directly, without creating a link in the fixture worktree.
 * @param {string} root Fixture repository directory.
 * @param {string} path Repository-relative index entry.
 * @param {string} target Symlink target stored verbatim in Git.
 * @returns {void}
 */
export function stageLink(root, path, target) {
  const blob = execFileSync('git', ['hash-object', '-w', '--stdin'], { cwd: root, env: gitEnvironment(), input: target, encoding: 'utf8', stdio: ['pipe', 'pipe', 'pipe'] }).trim()
  git(root, 'update-index', '--add', '--cacheinfo', `120000,${blob},${path}`)
}

/** Commit exact fixture files without invoking the developer's configured hooks. */
export function commitChanges(root, files) {
  for (const [path, contents] of Object.entries(files)) {
    mkdirSync(dirname(join(root, path)), { recursive: true })
    writeFileSync(join(root, path), contents)
    git(root, 'add', '--', path)
  }
  git(root, '-c', 'core.hooksPath=/dev/null', 'commit', '--quiet', '-m', 'fixture change')
  return git(root, 'rev-parse', 'HEAD')
}

/** Capture the real hook dispatch plan over exported fixture bytes without running heavy tools. */
export function plannedChecks(root, mode, input, options = {}) {
  const plans = []
  const { focusedBase, envOverrides = {} } = typeof options === 'string' ? { focusedBase: options } : options
  const env = { ...gitEnvironment(), ...envOverrides }
  delete env.VITEST_DEDUP_HOOK_PROFILE
  if (focusedBase) env.VITEST_DEDUP_HOOK_PROFILE = `focused:${focusedBase}`
  main([mode], { root, input, env, print() {}, check(_snapshot, steps) { plans.push(steps.map(step => step.join(' '))) } })
  return plans
}

/** The pre-push checks `paths` select, as command lines. */
export const prePush = paths => hookCommands('pre-push', paths, 'scope.diff').map(step => step.join(' '))

export const SLOW = ['cargo clippy', 'cargo test', 'cargo doc', 'cargo build', 'npm run check:coverage', 'npm run check:duplication', 'npm run check:corpus']

/**
 * Every command `npm run <script>` reaches, expanding nested `npm run` commands. Only command
 * positions count: `check:not-run` prints text that names `cargo test` and `npm run mutants`.
 */
export const npmChain = (script, scripts = JSON.parse(readFileSync(new URL('../../../package.json', import.meta.url), 'utf8')).scripts, seen = new Set()) => {
  if (seen.has(script)) return []
  seen.add(script)
  const body = scripts[script]
  assert.equal(typeof body, 'string', `npm script ${script}`)
  const commands = body.split(/&&|\|\||;/).map(command => command.trim())
  return [...commands, ...commands.flatMap(command => /^npm run ([\w:.-]+)$/.exec(command)?.[1] ?? []).flatMap(name => npmChain(name, scripts, seen))]
}

/** The quick lane's commands for `paths`, as command lines. */
export const LAYOUT = {
  bin: ['src/main.rs', 'src/stdout.rs', 'src/stdout/', 'src/cli/tests/imported_delivery.rs', 'src/cli/tests/'],
  lib: [{ module: 'cli', paths: ['src/cli.rs', 'src/cli/'] }, { module: 'lang', paths: ['src/lang.rs', 'src/lang/'] }, { module: 'model', paths: ['src/model.rs', 'src/model/'] }, { module: 'rules', paths: ['src/rules.rs', 'src/rules/'] }, { module: 'testing', paths: ['src/testing.rs', 'src/testing/'] }],
  testTargets: ['cli_ux', 'sarif_paths', 'next_modes'],
}

export const quick = (paths, diff = '') => quickCommands(paths, diff, 'scope.diff', LAYOUT).map(step => step.join(' '))

export const MANIFEST_SCRIPTS = JSON.parse(readFileSync(new URL('../../../package.json', import.meta.url), 'utf8')).scripts

/**
 * Every command a quick step reaches, expanding `npm run` and `npm test` chains, so a slow gate
 * nested in a selected script is seen.
 */
export const reached = step => {
  if (step === 'npm test') return [step, ...npmChain('test')]
  const name = /^npm run ([\w:.-]+)$/.exec(step)?.[1]
  return name ? [step, ...npmChain(name, MANIFEST_SCRIPTS)] : [step]
}

export // What the push hook runs and the quick lane never does.
const PUSH_ONLY = ['cargo build --release', 'cargo test', 'cargo llvm-cov', 'npm run check:coverage:rust', 'npm run check:corpus', 'npm run check:recall', 'npm run check:oracle', 'npm run verify:titles', 'npm run check:hooks', 'npm run check:behavior-runtime', 'npm run check:parameterization-runtime', 'npm run check:title-properties', 'npm run mutants', 'node scripts/check/check-coverage.mjs --rust', 'node scripts/check/check-collection-oracle.mjs', 'node scripts/check/check-duplicates-corpus.mjs']

export const QUICK_INVENTORY = 'node scripts/check/check-coverage.mjs --rust-inventory'

export const QUICK_EXCLUSIONS = 'node scripts/dev/cargo-tests.mjs test excluded_files -- cases6::the_analyzer_reads_the_owned_fixtures --exact'

export const assertQuick = steps => {
  for (const command of steps.flatMap(reached)) {
    if (command === QUICK_INVENTORY) continue
    // Bare coverage commands run Rust coverage too; only their `:js` and `--js` forms may run here.
    const exact = ['npm run check', 'npm run check:coverage', 'node scripts/check/check-coverage.mjs']
    assert.equal(exact.includes(command) || PUSH_ONLY.some(slow => command.startsWith(slow)), false, `${command} in ${steps.join(', ')}`)
  }
}

export const windowsCheck = 'cargo check --all-targets --all-features --locked --target x86_64-pc-windows-gnu'

/** Include the same scanner modules that the real push exports from its proposed commit. */
export function windowsFixture(body) {
  return fixture(root => {
    const modules = ['scripts/dev/windows-context.mjs', 'scripts/check/lib/rust-test-modules.mjs']
    commitChanges(root, Object.fromEntries(modules.map(path => [path, readFileSync(repoPath(path), 'utf8')])))
    return body(root)
  })
}

export const conditionalGuards = ['', 'r#'].flatMap(prefix => [
  [`${prefix}cfg attribute`, `#[${prefix}cfg(windows)]\n`, 1],
  [`${prefix}cfg_attr attribute`, `#[${prefix}cfg_attr(not(windows), cfg(any()))]\n`, 1],
  [`${prefix}cfg with plain test predicate`, `#[${prefix}cfg(${prefix}test)]\n`, 0],
  ...[['(', ')'], ['[', ']'], ['{', '}']].flatMap(([open, close]) => [
    [`${prefix}cfg macro ${open}windows${close}`, `const HOST: bool = ${prefix}cfg!${open}windows${close};\n`, 1],
    [`${prefix}cfg macro ${open}test${close}`, `const IN_TESTS: bool = ${prefix}cfg!${open}${prefix}test${close};\n`, 0],
    [`${prefix}cfg_select macro ${open}windows${close}`, `const SIZE: u32 = ${prefix}cfg_select!${open}windows => 1, _ => 0${close};\n`, 1],
  ]),
])

export const rustWhitespace = '\n\t\v\f\r \u0085\u200e\u200f\u2028\u2029'
