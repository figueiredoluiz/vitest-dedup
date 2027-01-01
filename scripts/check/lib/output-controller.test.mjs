import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { delimiter, join } from 'node:path'
import test from 'node:test'
import { fixtureGit, gitEnvironment } from '../../../npm/test/support/git.mjs'

const controller = new URL('../check-output-equivalence.mjs', import.meta.url).href
const posix = { skip: process.platform === 'win32' ? 'the equivalence controller and its executable shims require POSIX' : false }

/** A complete owned repository and Cargo provider; the gate, Git and comparison shim run unchanged. */
function fixture(t, { cached = false, changed = false, empty = false, failed = false, count = 1 } = {}) {
  const root = mkdtempSync(join(tmpdir(), 'equivalence-controller-'))
  t.after(() => rmSync(root, { recursive: true, force: true }))
  const executable = (path, body) => {
    writeFileSync(path, `#!${process.execPath}\n${body}\n`)
    chmodSync(path, 0o755)
    return path
  }
  writeFileSync(join(root, 'Cargo.toml'), '[package]\nname="owned"\nversion="0.1.0"\n')
  fixtureGit(root, ['init', '--quiet'])
  fixtureGit(root, ['add', 'Cargo.toml'])
  fixtureGit(root, ['commit', '--quiet', '-m', 'test(fixture): establish baseline'])
  fixtureGit(root, ['tag', 'v0.1.0'])
  const revision = fixtureGit(root, ['rev-parse', 'HEAD'])
  const body = (version, output) => `console.log(process.argv[2] === '--version' ? 'vitest-dedup ${version}' : ${JSON.stringify(output)})`
  const baselineBody = body('0.1.0', 'owned result')
  const candidate = executable(join(root, 'candidate'), body('0.2.0', changed ? 'changed result' : 'owned result'))
  const binary = join(root, 'target', 'equivalence', revision, 'vitest-dedup')
  if (cached) {
    mkdirSync(join(root, 'target', 'equivalence', revision), { recursive: true })
    executable(binary, baselineBody)
  }
  const suite = executable(join(root, 'suite'), `
    const {spawnSync} = require('node:child_process');
    if (!${empty}) for (let i=0; i<${count}; i++) {
      const result = spawnSync(process.env['CARGO_BIN_EXE_vitest-dedup'], [], {encoding:'utf8'});
      if (result.status !== 0) throw new Error(result.stderr);
    }
    process.exitCode = ${failed ? 1 : 0};
  `)
  const tools = join(root, 'tools'), calls = join(root, 'cargo-calls')
  mkdirSync(tools)
  writeCargoProvider({executable, tools, calls, baselineBody, suite});
  const driver = join(root, 'driver.mjs')
  writeFileSync(driver, `import {runOutputEquivalence} from ${JSON.stringify(controller)};
    process.exitCode = runOutputEquivalence(JSON.parse(process.env.CONTROLLER_ARGS), ${JSON.stringify(root)});`)
  const run = (explicitRef = true) => spawnSync(process.execPath, [driver], {
    cwd: root, encoding: 'utf8', timeout: 30_000, maxBuffer: 1024 * 1024,
    env: { ...gitEnvironment(), PATH: tools + delimiter + process.env.PATH,
      CONTROLLER_ARGS: JSON.stringify([...(explicitRef ? ['--ref', revision] : []), '--suites', 'rust', candidate]) },
  })
  return { run, root, binary, calls }
}

test('a cold baseline build and cached run agree through real records, with version normalization', posix, t => {
  const f = fixture(t)
  const cold = f.run(false)
  assert.equal(cold.status, 0, cold.stderr)
  assert.match(cold.stdout, /rust: 1 invocations/)
  assert.match(cold.stdout, /output equivalent: 1 invocations, 0 mismatches/)
  assert.match(cold.stderr, /building baseline v0\.1\.0/)
  assert.ok(existsSync(f.binary))
  const warm = f.run()
  assert.equal(warm.status, 0, warm.stderr)
  assert.doesNotMatch(warm.stderr, /building baseline/)
  const calls = readFileSync(f.calls, 'utf8').trim().split('\n').map(JSON.parse)
  assert.equal(calls.filter(args => args[0] === 'build').length, 1)
  assert.equal(calls.filter(args => args[0] === 'test').length, 2)
})

test('the controller refuses changed output and bounds the mismatch summary', posix, t => {
  const f = fixture(t, { cached: true, changed: true, count: 21 })
  const result = f.run()
  assert.equal(result.status, 1, result.stderr)
  assert.equal((result.stdout.match(/MISMATCH \[rust\]/g) ?? []).length, 20)
  assert.match(result.stdout, /1 more mismatches/)
  assert.match(result.stdout, /output differs: 21 of 21 invocations/)
  assert.match(result.stdout, /owned result/)
  assert.match(result.stdout, /changed result/)
})

test('an empty suite and a failing equivalent suite are separate failures', posix, t => {
  const empty = fixture(t, { cached: true, empty: true }).run()
  assert.equal(empty.status, 1, empty.stderr)
  assert.match(empty.stdout, /EMPTY rust: it made no analyzer invocation/)
  const failed = fixture(t, { cached: true, failed: true }).run()
  assert.equal(failed.status, 1, failed.stderr)
  assert.match(failed.stdout, /output equivalent: 1 invocations, 0 mismatches/)
  assert.match(failed.stdout, /GATE FAILED rust:/)
})

/** Replace only Cargo: baseline bytes and executable inventory are explicit fixture outputs. */
function writeCargoProvider({executable, tools, calls, baselineBody, suite}) {
  executable(join(tools, 'cargo'), `
    const fs = require('node:fs'), path = require('node:path');
    const args = process.argv.slice(2);
    fs.appendFileSync(${JSON.stringify(calls)}, JSON.stringify(args)+'\\n');
    if (args[0] === 'build') {
      const release = path.join(args[args.indexOf('--target-dir')+1], 'release');
      fs.mkdirSync(release, {recursive:true});
      const binary = path.join(release, 'vitest-dedup');
      fs.writeFileSync(binary, ${JSON.stringify(`#!${process.execPath}
${baselineBody}
`)}); fs.chmodSync(binary, 0o755);
    } else if (args[0] === 'test') {
      console.log(JSON.stringify({reason:'compiler-artifact', profile:{test:false}, executable:'ignored'}));
      console.log(JSON.stringify({reason:'compiler-artifact', profile:{test:true}, executable:${JSON.stringify(suite)}}));
    } else throw new Error('unexpected Cargo command');
  `)
}
