import { execFileSync } from 'node:child_process'

/** Fixture commands never inherit repository selectors, signing policy or global excludes. */
export function gitEnvironment(base = process.env) {
  const env = Object.fromEntries(Object.entries(base).filter(([name]) => !name.toUpperCase().startsWith('GIT_')))
  return { ...env, GIT_CONFIG_NOSYSTEM: '1', GIT_CONFIG_GLOBAL: process.platform === 'win32' ? 'NUL' : '/dev/null' }
}

/** Execute Git inside one owned fixture, with explicit identity and no caller hook configuration. */
export function fixtureGit(root, args) {
  return execFileSync('git', ['-c', 'user.name=Fixture', '-c', 'user.email=fixture@example.invalid', ...args], {
    cwd: root, env: gitEnvironment(), encoding: 'utf8', stdio: ['pipe', 'pipe', 'pipe'],
  }).trim()
}
