import assert from 'node:assert/strict'
import test from 'node:test'
import { installedNpmVersion, supportsTrustedPublishing } from '../../scripts/release/check-npm-trusted-publishing.mjs'

for (const [version, expected] of [
  ['11.5.0', false], ['11.5.1', true], ['11.5.2', true], ['11.10.0', true],
  ['10.99.99', false], ['12.0.0', true], ['11.5.1-rc.1', true],
  ['11.5.1+build.2', true], [' 11.5.1\n', true], ['', false], ['v11.5.1', false], ['garbage', false],
]) {
  test(`trusted publishing version ${JSON.stringify(version)} is ${expected}`, () => {
    assert.equal(supportsTrustedPublishing(version), expected)
  })
}

test('installed npm checks command outcome before interpreting the trimmed version', () => {
  const run = (stdout, status = 0, stderr = '') => () => ({ stdout, status, stderr })
  assert.equal(installedNpmVersion(run(' 11.5.1\n')), '11.5.1')
  assert.throws(() => installedNpmVersion(run('12.0.0', 2, 'owned npm failure')), /exit code 2: owned npm failure/)
  const failure = new Error('spawn failed')
  assert.throws(() => installedNpmVersion(() => ({ error: failure })), error => error === failure)
  for (const value of ['', 'invalid', '11.5.0']) {
    assert.throws(() => installedNpmVersion(run(value)), /does not support trusted publishing/)
  }
})

test('the installed version uses the selected portable npm invocation', () => {
  const calls = []
  assert.equal(installedNpmVersion((...args) => {
    calls.push(args)
    return { status: 0, stdout: '11.5.1', stderr: '' }
  }, { executable: 'owned-node', prefixArguments: ['owned-npm-cli.js'] }), '11.5.1')
  assert.deepEqual(calls, [[
    'owned-node', ['owned-npm-cli.js', '--version'],
    { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] },
  ]])
})
