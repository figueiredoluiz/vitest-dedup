// Unit tests for the npm launcher.
//
// Every one of these exercises a path a user hits on a bad day: an unsupported platform, an
// install that dropped optional dependencies, a binary without the execute bit, a Ctrl-C. The
// launcher's contract is that none of those produce a stack trace and none of them are reported
// as exit code 1, which is reserved for "the quality gate failed".
import assert from 'node:assert/strict'
import test from 'node:test'
import { EventEmitter } from 'node:events'
import { spawnSync } from 'node:child_process'
import { chmod, mkdir, mkdtemp, readFile, readdir, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

import { TARGETS, detectLibc, resolveBinary, run, targetFor } from '../lib/launcher.mjs'

// Resolution cases share the platform triple, while keeping failure expectations in each test.
const linuxPackageOptions = (manifest) => ({
  platform: 'linux',
  arch: 'x64',
  libc: 'gnu',
  override: '',
  resolvePackage: () => manifest,
})

test('every published target resolves from its own platform triple', () => {
  let resolved = 0
  for (const [key, target] of Object.entries(TARGETS)) {
    const found = targetFor(target.platform, target.arch, target.libc)
    assert.equal(found.key, key)
    assert.equal(found.packageName, target.packageName)
    resolved += 1
  }
  // A floor, not decoration: an empty manifest would make the loop above vacuously pass.
  assert.ok(resolved >= 8, `only resolved ${resolved} targets`)
})

test('linux resolution discriminates glibc from musl', () => {
  assert.equal(targetFor('linux', 'x64', 'gnu').packageName, 'vitest-dedup-linux-x64-gnu')
  assert.equal(targetFor('linux', 'x64', 'musl').packageName, 'vitest-dedup-linux-x64-musl')
  assert.equal(targetFor('linux', 'arm64', 'gnu').packageName, 'vitest-dedup-linux-arm64-gnu')
  assert.equal(targetFor('linux', 'arm64', 'musl').packageName, 'vitest-dedup-linux-arm64-musl')
})

test('windows targets carry the .exe binary name', () => {
  assert.equal(targetFor('win32', 'x64').binaryName, 'vitest-dedup.exe')
  assert.equal(targetFor('win32', 'x64').packageName, 'vitest-dedup-windows-x64-msvc')
  assert.equal(targetFor('win32', 'arm64').packageName, 'vitest-dedup-windows-arm64-msvc')
})

test('an unsupported platform is named, not stack-traced', async () => {
  assert.throws(
    () => targetFor('freebsd', 'x64'),
    /unsupported platform freebsd-x64.*darwin-arm64.*win32-x64.*cargo install vitest-dedup@\d+\.\d+\.\d+/s,
  )
  // The source-build hint names this launcher's own version, never "whatever is newest".
  const { version } = JSON.parse(await readFile(join(dirname(fileURLToPath(import.meta.url)), '..', '..', 'package.json'), 'utf8'))
  assert.throws(() => targetFor('freebsd', 'x64'), new RegExp(`cargo install vitest-dedup@${version.replace(/\./g, '\\.')}`))
  // A 32-bit linux host is the realistic case: supported platform, unsupported architecture.
  assert.throws(() => targetFor('linux', 'ia32', 'gnu'), /unsupported platform linux-ia32-gnu/)
})

test('libc detection falls back to the statically linked build', () => {
  assert.equal(detectLibc({ getReport: () => ({ header: { glibcVersionRuntime: '2.39' } }) }), 'gnu')
  assert.equal(detectLibc({ getReport: () => ({ header: {} }) }), 'musl')
  assert.equal(detectLibc({ getReport: () => { throw new Error('blocked') } }), 'musl')
  // `null`, not `undefined`: the parameter defaults to `process.report`, so passing `undefined`
  // silently reads the *host's* real libc -- which is 'musl' on a macOS developer machine and
  // 'gnu' on a glibc CI runner. The case under test is "no report available at all".
  assert.equal(detectLibc(null), 'musl')
})

test('a missing platform package says how to fix the install', () => {
  assert.throws(
    () =>
      resolveBinary({
        platform: 'linux',
        arch: 'x64',
        libc: 'gnu',
        override: '',
        resolvePackage() {
          throw new Error('Cannot find module')
        },
      }),
    /vitest-dedup-linux-x64-gnu is not installed.*optional dependencies.*VITEST_DEDUP_BINARY/s,
  )
})

test('a platform package without a runnable binary is reported as such', async () => {
  const directory = await mkdtemp(join(tmpdir(), 'vitest-dedup-empty-'))
  const manifest = join(directory, 'package.json')
  await writeFile(manifest, '{}\n')
  assert.throws(
    () =>
      resolveBinary(linuxPackageOptions(manifest)),
    /no vitest-dedup binary at /,
  )
})

test('a non-executable binary is reported as such', async (t) => {
  if (process.platform === 'win32') return t.skip('no execute bit on Windows')
  const directory = await mkdtemp(join(tmpdir(), 'vitest-dedup-mode-'))
  await mkdir(join(directory, 'bin'), { recursive: true })
  const manifest = join(directory, 'package.json')
  const binary = join(directory, 'bin', 'vitest-dedup')
  await writeFile(manifest, '{}\n')
  await writeFile(binary, '#!/bin/sh\nexit 0\n')
  await chmod(binary, 0o644)
  assert.throws(
    () =>
      resolveBinary(linuxPackageOptions(manifest)),
    /is not executable/,
  )
})

test('resolution walks the real platform package layout', async () => {
  const directory = await mkdtemp(join(tmpdir(), 'vitest-dedup-platform-'))
  await mkdir(join(directory, 'bin'), { recursive: true })
  const manifest = join(directory, 'package.json')
  const binary = join(directory, 'bin', 'vitest-dedup')
  await writeFile(manifest, '{}\n')
  await writeFile(binary, '#!/bin/sh\nexit 0\n')
  await chmod(binary, 0o755)
  assert.equal(
    resolveBinary({
      ...linuxPackageOptions(manifest),
      resolvePackage(specifier) {
        assert.equal(specifier, 'vitest-dedup-linux-x64-gnu/package.json')
        return manifest
      },
    }),
    binary,
  )
})

test('VITEST_DEDUP_BINARY overrides platform resolution entirely', async () => {
  const directory = await mkdtemp(join(tmpdir(), 'vitest-dedup-override-'))
  const binary = join(directory, 'locally-built')
  await writeFile(binary, '#!/bin/sh\nexit 0\n')
  await chmod(binary, 0o755)
  assert.equal(
    resolveBinary({
      platform: 'linux',
      override: binary,
      resolvePackage() {
        throw new Error('resolution must not be attempted when an override is set')
      },
    }),
    binary,
  )
})

/** Emit a native child result asynchronously, matching child_process.spawn's contract. */
function mockChild({ status = null, signal = null, error } = {}) {
  const child = new EventEmitter()
  child.kill = () => true
  queueMicrotask(() => {
    if (error) child.emit('error', error)
    child.emit('close', status, signal)
  })
  return child
}

test('argv is forwarded verbatim', async () => {
  let seen
  await run(['check', 'src', '--no-metrics', '--rule', 'duplicate-test=warning', '--', '--not-a-flag'], {
    binary: '/controlled/vitest-dedup',
    spawn(binary, args, options) {
      seen = { binary, args, options }
      return mockChild({ status: 0, signal: null })
    },
  })
  assert.deepEqual(seen, {
    binary: '/controlled/vitest-dedup',
    args: ['check', 'src', '--no-metrics', '--rule', 'duplicate-test=warning', '--', '--not-a-flag'],
    options: { stdio: 'inherit' },
  })
})

for (const signal of ['SIGINT', 'SIGTERM']) {
  test(`launcher forwards ${signal} to its child and removes its handlers`, () => {
    const module = new URL('../lib/launcher.mjs', import.meta.url).href
    const source = `import { run } from ${JSON.stringify(module)};
      import { EventEmitter } from 'node:events';
      const signal=${JSON.stringify(signal)}, killed=[];
      const before=process.listenerCount(signal);
      const status=await run([], {binary:'/controlled/vitest-dedup', spawn() {
        const child=new EventEmitter();
        child.kill=value=>{killed.push(value);return true};
        queueMicrotask(()=>{process.emit(signal);child.emit('close',0,null)});
        return child;
      }});
      console.log(JSON.stringify({status,killed,before,after:process.listenerCount(signal)}));`
    const child = spawnSync(process.execPath, ['--input-type=module', '-e', source], {
      encoding: 'utf8', timeout: 10_000,
    })
    assert.equal(child.status, 0, child.stderr)
    assert.deepEqual(JSON.parse(child.stdout), { status: 0, killed: [signal], before: 0, after: 0 })
  })
}

test('all three documented exit codes are forwarded unchanged', async () => {
  const listeners = ['SIGINT', 'SIGTERM'].map(signal => process.listenerCount(signal))
  for (const status of [0, 1, 2]) {
    assert.equal(
      await run([], { binary: '/controlled/vitest-dedup', spawn: () => mockChild({ status, signal: null }) }),
      status,
      `exit code ${status}`,
    )
    assert.deepEqual(['SIGINT', 'SIGTERM'].map(signal => process.listenerCount(signal)), listeners)
  }
})

test('launcher-side failures report 2, never 1', async () => {
  let diagnostic = ''
  const stderr = { write: (value) => { diagnostic += value } }

  assert.equal(
    await run([], {
      binary: '/controlled/vitest-dedup',
      spawn: () => mockChild({ error: new Error('permission denied') }),
      stderr,
    }),
    2,
  )
  assert.match(diagnostic, /^vitest-dedup: failed to start .*permission denied/m)

  // An unknown outcome must not be reported as a clean run.
  assert.equal(
    await run([], {
      binary: '/controlled/vitest-dedup',
      spawn: () => mockChild(),
      stderr,
    }),
    2,
  )
})

test('resolution failures stop before spawning and return an operational error', async () => {
  const directory = await mkdtemp(join(tmpdir(), 'vitest-dedup-missing-'))
  const original = process.env.VITEST_DEDUP_BINARY
  let diagnostic = ''
  try {
    process.env.VITEST_DEDUP_BINARY = join(directory, 'missing-binary')
    assert.equal(await run([], {
      spawn: () => assert.fail('an unresolved binary must not be spawned'),
      stderr: { write: value => { diagnostic += value } },
    }), 2)
    assert.match(diagnostic, /^vitest-dedup: no vitest-dedup binary at /)
    assert.doesNotMatch(diagnostic, /\n\s+at /)
  } finally {
    if (original === undefined) delete process.env.VITEST_DEDUP_BINARY
    else process.env.VITEST_DEDUP_BINARY = original
  }
})

test('synchronous spawn failures return an operational error without leaking signal handlers', async () => {
  const listeners = ['SIGINT', 'SIGTERM'].map(signal => process.listenerCount(signal))
  let diagnostic = ''
  assert.equal(await run([], {
    binary: '/controlled/vitest-dedup',
    spawn: () => { throw new Error('invalid spawn options') },
    stderr: { write: value => { diagnostic += value } },
  }), 2)
  assert.match(diagnostic, /^vitest-dedup: failed to start .*invalid spawn options/)
  assert.deepEqual(['SIGINT', 'SIGTERM'].map(signal => process.listenerCount(signal)), listeners)
})

test('a signalled analyzer reports the shell convention, not a quality-gate failure', async () => {
  let diagnostic = ''
  assert.equal(
    await run([], {
      binary: '/controlled/vitest-dedup',
      spawn: () => mockChild({ signal: 'SIGINT' }),
      stderr: { write: (value) => { diagnostic += value } },
    }),
    130,
  )
  assert.match(diagnostic, /terminated by SIGINT/)
})

// Supply-chain scanners flag a URL or IP address literal in a package's code as something it may
// fetch at runtime. The launcher fetches nothing, so none of its shipped code carries one.
const NETWORK_LITERAL =
  /\b[a-z][a-z0-9+.-]*:\/\/|\b\d{1,3}(?:\.\d{1,3}){3}\b|(?:[0-9a-f]{1,4}:){7}[0-9a-f]{1,4}|(?:[0-9a-f]{1,4}:){1,7}:(?:[0-9a-f]{1,4})?|::1\b/i

test('the literal check recognizes every URL scheme and IP form in scope, and not ordinary text', () => {
  for (const literal of ['http://a', 'https://a', 'ftp://example.com', 'wss://h/p', '10.0.0.1', '::1', 'fe80::1', '2001:db8::1', '1:2:3:4:5:6:7:8']) {
    assert.match(literal, NETWORK_LITERAL, literal)
  }
  for (const text of ['node:fs', 'a ? b : c', '12:30', '1.2.3', 'v0.5.0', 'unsupported platform linux-x64']) {
    assert.doesNotMatch(text, NETWORK_LITERAL, text)
  }
})

test('the shipped launcher code contains no URL or IP address literal', async () => {
  const root = join(dirname(fileURLToPath(import.meta.url)), '..')
  const files = []
  // package.json ships npm/bin/ and npm/lib/ recursively, so the scan does too.
  const collect = async (directory) => {
    for (const entry of await readdir(directory, { withFileTypes: true })) {
      const file = join(directory, entry.name)
      if (entry.isDirectory()) await collect(file)
      else files.push(file)
    }
  }
  for (const directory of ['bin', 'lib']) await collect(join(root, directory))
  assert.ok(files.length >= 3, `expected the launcher files, found ${files.length}`)
  for (const file of files) {
    assert.doesNotMatch(await readFile(file, 'utf8'), NETWORK_LITERAL, `${file} carries a URL or IP address literal`)
  }
})

// A signal sent to the wrapper PID must also stop and reap its native child.
test('launcher forwards SIGTERM and reaps the native child', { skip: process.platform === 'win32', timeout: 10000 }, async (t) => {
  const { spawn } = await import('node:child_process')
  const { once } = await import('node:events')
  const { setTimeout: delay } = await import('node:timers/promises')
  const entry = fileURLToPath(new URL('../bin/vitest-dedup.js', import.meta.url))
  const wrapper = spawn(process.execPath, [entry, '-e', 'console.log(process.pid); setInterval(() => {}, 1000)'], {
    env: { ...process.env, VITEST_DEDUP_BINARY: process.execPath }, stdio: ['ignore', 'pipe', 'pipe'],
  })
  let nativePid
  t.after(() => {
    wrapper.kill('SIGKILL')
    if (nativePid) { try { process.kill(nativePid, 'SIGKILL') } catch {} }
  })
  const exited = once(wrapper, 'exit')
  const [data] = await once(wrapper.stdout, 'data')
  nativePid = Number(String(data).trim())
  assert.ok(Number.isInteger(nativePid) && nativePid > 0)
  wrapper.kill('SIGTERM')
  const status = await Promise.race([exited, delay(3000).then(() => { throw new Error('launcher did not exit') })])
  await delay(50)
  assert.throws(() => process.kill(nativePid, 0), { code: 'ESRCH' }, 'native child survived wrapper termination')
  assert.equal(status[0], 143)
  assert.equal(status[1], null)
  nativePid = undefined
})
