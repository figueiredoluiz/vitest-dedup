import assert from 'node:assert/strict'
import { spawnSync } from "node:child_process"
import { mkdirSync, writeFileSync } from "node:fs"

import { dirname, join, resolve } from "node:path"
import { test } from 'node:test'
import { crateLayout, rootModules, quickChange, quickRustTests, windowsSensitive } from "./verify.mjs"

import { git, fixture, commitChanges, plannedChecks, quick, windowsCheck, windowsFixture, conditionalGuards, rustWhitespace, repoPath } from "../../npm/test/support/verify.mjs"
import { gitEnvironment } from '../../npm/test/support/git.mjs'

test('the crate layout is read from this checkout', () => {
  const layout = crateLayout(repoPath('.'))
  for (const path of ['src/main.rs', 'src/diagnostics.rs', 'src/rss.rs', 'src/stdout.rs', 'src/memory_roof_tests.rs']) assert.ok(layout.bin.includes(path), path)
  assert.equal(layout.bin.includes('src/tests.rs'), false, 'an inline module has no file to change')
  for (const module of ['cli', 'lang', 'rules', 'testing', 'confine']) assert.ok(layout.lib.some(entry => entry.module === module), module)
  for (const target of ['cli_process', 'cli_ux', 'docs_contract', 'imported_delivery', 'next_modes']) assert.ok(layout.testTargets.includes(target), target)
  assert.deepEqual(quickRustTests(['tests/cli_process.rs', 'tests/imported_delivery.rs'], layout), [['node', 'scripts/dev/cargo-tests.mjs', 'test', 'cli_process', 'imported_delivery']])
  for (const path of ['src/main.rs', 'src/stdout.rs']) {
    assert.deepEqual(quickRustTests([path], layout), [
      ['node', 'scripts/dev/cargo-tests.mjs', 'bin'],
      ['node', 'scripts/dev/cargo-tests.mjs', 'test', 'cli_process', 'imported_delivery'],
    ], path)
  }
  assert.equal(layout.testTargets.includes('support'), false)
})

test('a test directory with main.rs is an integration target; a helper directory is not', () => fixture(root => {
  for (const [path, text] of [['tests/flat.rs', ''], ['tests/nested/main.rs', 'mod part;\n'], ['tests/nested/part.rs', ''], ['tests/support/mod.rs', '']]) {
    mkdirSync(dirname(join(root, path)), { recursive: true })
    writeFileSync(join(root, path), text)
  }
  const layout = crateLayout(root)
  assert.deepEqual(layout.testTargets.sort(), ['flat', 'nested'])
  assert.deepEqual(quickRustTests(['tests/nested/part.rs'], layout), [['node', 'scripts/dev/cargo-tests.mjs', 'test', 'nested']])
}))

test('a crate root owns its declared files, honouring #[path] through other attributes', () => {
  assert.deepEqual(rootModules('pub mod cli;\n#[cfg(test)]\n#[path = "cli/tests/x.rs"]\nmod x_tests;\nmod tests {\n}\npub(crate) mod testing;\n'), [
    { module: 'cli', paths: ['src/cli.rs', 'src/cli/'] },
    { module: 'x_tests', paths: ['src/cli/tests/x.rs', 'src/cli/tests/'] },
    { module: 'testing', paths: ['src/testing.rs', 'src/testing/'] },
  ])
  // A `#[path]` separated from its declaration by code applies to nothing.
  assert.deepEqual(rootModules('#[path = "a/b.rs"]\nfn f() {}\nmod c;\n'), [{ module: 'c', paths: ['src/c.rs', 'src/c/'] }])
  // Comments and blank lines are whitespace, and an attribute may share the declaration's line.
  const commented = rootModules('#[path = "cli/tests/x.rs"]\n// Binary-only tests.\n\n/* kept */ /// doc\nmod x_tests;\n#[cfg(test)] #[path = "y.rs"] mod y; // mod z;\nmod tests_inline {}\n')
  assert.deepEqual(commented, [{ module: 'x_tests', paths: ['src/cli/tests/x.rs', 'src/cli/tests/'] }, { module: 'y', paths: ['src/y.rs', 'src/'] }])
  const layout = { bin: ['src/main.rs', ...commented.flatMap(entry => entry.paths)], lib: [{ module: 'cli', paths: ['src/cli.rs', 'src/cli/'] }], testTargets: [] }
  for (const path of ['src/cli/tests/x.rs', 'src/cli/tests/x/child.rs', 'src/cli/tests/sibling.rs']) assert.ok(quickRustTests([path], layout).some(step => step.join(' ') === 'node scripts/dev/cargo-tests.mjs bin'), path)
  // A `#[path]` value names the file Git reports, whatever its spelling.
  for (const spelling of ['./cli/tests/x.rs', 'cli/./tests/../tests/x.rs', 'cli\\\\tests\\\\x.rs']) {
    assert.deepEqual(rootModules(`#[path = "${spelling}"]\nmod x_tests;\n`), [{ module: 'x_tests', paths: ['src/cli/tests/x.rs', 'src/cli/tests/'] }], spelling)
  }
})

test('the Windows cross-check follows changed Rust lines that name cfg, filesystem calls or paths', () => {
  const rustDiff = line => `diff --git a/src/a.rs b/src/a.rs\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -1 +1 @@\n${line}\n`
  for (const line of ['+#[cfg(windows)]', '+#[cfg_attr(windows, path = "windows.rs")]', '-    std::fs::write(path, bytes)?;', '+fn read(path: &Path) {}', '+let p = PathBuf::new();', '+    path.canonicalize()', '+use std::os::unix::fs::symlink;', '+const S: char = std::path::MAIN_SEPARATOR;']) {
    assert.equal(windowsSensitive(['src/a.rs'], rustDiff(line)), true, line)
  }
  for (const line of ['+let total = count + 1;', ' #[cfg(windows)]']) assert.equal(windowsSensitive(['src/a.rs'], rustDiff(line)), false, line)
  // The `---`/`+++` headers name the file, which is not a changed line, even when the name would match.
  assert.equal(windowsSensitive(['src/Path.rs'], 'diff --git a/src/Path.rs b/src/Path.rs\n--- a/src/Path.rs\n+++ b/src/Path.rs\n+let n = 1;\n'), false)
  // Only Rust lines count; a Cargo manifest or an unknown scope always does.
  assert.equal(windowsSensitive(['docs/a.md'], 'diff --git a/docs/a.md b/docs/a.md\n+std::fs::write and cfg\n'), false)
  assert.equal(windowsSensitive(['Cargo.toml'], ''), true)
  assert.equal(windowsSensitive(null, ''), true)
  assert.ok(quick(['src/a.rs'], rustDiff('+#[cfg(windows)]')).includes('cargo check --all-targets --all-features --locked --target x86_64-pc-windows-gnu'))
})

const WINDOWS_GUARDS = [
  ['nested multiline Windows', '#[cfg(\n    all(not(target_arch = "aarch64"), windows)\n)]\n', 1],
  ['commented Windows', '#[cfg /* platform */ (windows)]\n', 1],
  ['Windows after a longer raw literal', 'const RAW: &str = r###########"ends in backslash\\"###########;\n#[cfg(windows)]\n', 1],
  ['literal mentioning Windows', 'const EXAMPLE: &str = "#[cfg(windows)]";\n', 0],
  ['test-only', '#[cfg(not(test))]\n', 0],
  ['ordinary', '', 0],
  ['Rust whitespace in a Windows attribute', `#[cfg${rustWhitespace}(windows)]\n`, 1],
  ['Rust whitespace in a test-only attribute', `#[cfg${rustWhitespace}(test)]\n`, 0],
  ['a Unicode macro name ending in cfg', 'const CHECK: bool = Ωcfg!(windows);\n', 0],
  ['an astral character before the guard', `const CHARS: [char; 2] = ['🦀','"'];\n#[cfg(windows)]\n`, 1],
  ['a Unicode escape before the guard', "const CHARS: [char; 2] = ['\\u{1_F___980}','\"'];" + '\n#[cfg(windows)]\n', 1],
  ['a quoted shebang before the guard', '#!/usr/bin/env rust-script "\n#[cfg(windows)]\n', 1],
  ['an inner Windows attribute after comment trivia', '#! /* preamble */ [cfg(windows)]\n', 1],
  ['an inner test-only attribute after comment trivia', '#! /* preamble */ [cfg(test)]\n', 0],
  ...conditionalGuards,
]
for (const [name, guard, expected] of WINDOWS_GUARDS) test(`a body-only edit with ${name} selects the expected Windows checks`, () => windowsFixture(root => {
  const path = 'src/memory.rs'
  const body = value => `${guard}fn get_size() -> u32 {\n    let size = ${value};\n    size\n}\n`
  const base = commitChanges(root, { [path]: body(1) })
  git(root, 'update-ref', 'refs/remotes/origin/main', base)
  writeFileSync(join(root, path), body(2))
  const [quickPlan] = plannedChecks(root, 'quick')
  const head = commitChanges(root, { [path]: body(2) })
  const push = `refs/heads/topic ${head} refs/heads/topic ${'0'.repeat(head.length)}\n`
  const [pushPlan] = plannedChecks(root, 'pre-push', push, base)
  const binary = join('target', 'debug', process.platform === 'win32' ? 'vitest-dedup.exe' : 'vitest-dedup')
  assert.ok(pushPlan.includes(`node scripts/check/check-recall.mjs ${binary}`))
  assert.deepEqual([quickPlan, pushPlan].map(plan => plan.filter(step => step === windowsCheck).length), [expected, expected])
}))

test('focused push finds a Windows body edit only in the outgoing range', () => windowsFixture(root => {
  const path = 'src/memory.rs'
  const source = value => `#[cfg(windows)]\nfn memory() -> u32 {\n    ${value}\n}\n`
  const base = commitChanges(root, { [path]: source(1), 'src/plain.rs': 'fn plain() {}\n' })
  git(root, 'update-ref', 'refs/remotes/origin/main', base)
  const remote = commitChanges(root, { [path]: source(2) })
  const proposed = commitChanges(root, { [path]: source(1), 'src/plain.rs': 'fn changed() {}\n' })
  writeFileSync(join(root, path), 'fn memory() -> u32 { 3 }\n')
  writeFileSync(join(root, 'scripts/dev/windows-context.mjs'), 'process.stdout.write("clear")\n')
  const [newBranch] = plannedChecks(root, 'pre-push', `refs/heads/topic ${proposed} refs/heads/topic ${'0'.repeat(proposed.length)}\n`, base)
  const [incremental] = plannedChecks(root, 'pre-push', `refs/heads/topic ${proposed} refs/heads/topic ${remote}\n`, base)
  assert.deepEqual([newBranch, incremental].map(plan => plan.filter(step => step === windowsCheck).length), [0, 1])
}))

test('quick runs the Windows cross-check when Git omits Rust source context', () => fixture(root => {
  const path = 'src/memory.rs'
  const base = commitChanges(root, { [path]: 'fn first() {}\n', '.gitattributes': `${path} -diff\n` })
  git(root, 'update-ref', 'refs/remotes/origin/main', base)
  writeFileSync(join(root, path), 'fn second() {}\n')
  const [plan] = plannedChecks(root, 'quick')
  assert.equal(plan.filter(step => step === windowsCheck).length, 1)
}))

test('blank lines at the Rust context cutoff cannot hide a late Windows guard', () => fixture(root => {
  const path = 'src/memory.rs'
  const source = value => `fn helper() -> u32 { ${value} }${'\n'.repeat(100_002)}#[cfg(windows)]\nfn windows() -> u32 { helper() }\n`
  const base = commitChanges(root, { [path]: source(1) })
  git(root, 'update-ref', 'refs/remotes/origin/main', base)
  writeFileSync(join(root, path), source(2))
  const [plan] = plannedChecks(root, 'quick')
  assert.equal(plan.filter(step => step === windowsCheck).length, 1)
}))

test('the Windows selector uses the same context regardless of caller Git diff settings', () => fixture(root => {
  const path = 'src/memory.rs'
  const plain = 'src/plain.rs'
  const source = value => `fn helper() -> u32 {\n    ${value}\n}\n\n#[cfg(windows)]\nfn memory() -> u32 { helper() }\n`
  const base = commitChanges(root, { [path]: source(1), [plain]: 'fn first() {}\n' })
  git(root, 'update-ref', 'refs/remotes/origin/main', base)
  writeFileSync(join(root, path), source(2))
  const settings = [
    { GIT_DIFF_OPTS: '--unified=1' },
    { GIT_LITERAL_PATHSPECS: '1' },
    { GIT_GLOB_PATHSPECS: '1' },
  ]
  const crossChecks = () => settings.map(env => {
    const [plan] = plannedChecks(root, 'quick', undefined, { envOverrides: env })
    return plan.filter(step => step === windowsCheck).length
  })
  assert.deepEqual(crossChecks(), [1, 1, 1])
  writeFileSync(join(root, path), source(1))
  writeFileSync(join(root, plain), 'fn second() {}\n')
  assert.deepEqual(crossChecks(), [0, 0, 0])
}))

test('an unknown path runs every quick check, and still no push-only gate', () => {
  const steps = quick(['.cargo/config.toml'])
  for (const step of ['cargo fmt --all --check', 'npm run test:action', 'npm test', 'npm run pack:check', 'npm run test:dev-checks', 'npm run test:check-lib', 'npm run check:duplication', 'npm run check:coverage:js', 'cargo clippy --all-targets --all-features --locked', 'cargo doc --no-deps --document-private-items --locked', 'cargo check --all-targets --all-features --locked --target x86_64-pc-windows-gnu', 'node scripts/dev/cargo-tests.mjs lib']) assert.ok(steps.includes(step), step)
  assert.deepEqual(steps, quick(null))
  assert.equal(new Set(steps).size, steps.length)
})

test('a script change runs its suites, duplication and JavaScript coverage, and compiles nothing', () => {
  for (const [path, suite] of [['scripts/dev/a.mjs', 'npm run test:dev-checks'], ['scripts/check/a.mjs', 'npm run test:check-lib'], ['action.yml', 'npm run test:action'], ['npm/a.mjs', 'npm run pack:check']]) {
    const steps = quick([path])
    assert.ok(steps.includes(suite) && steps.includes('npm run check:duplication') && steps.includes('npm run check:coverage:js'), steps.join())
    assert.equal(steps.some(step => step.startsWith('cargo') || step.includes('cargo-tests')), false, steps.join())
  }
})

test('the quick scope is the working tree against main, untracked files included', () => fixture(root => {
  git(root, 'update-ref', 'refs/remotes/origin/main', git(root, 'rev-parse', 'HEAD'))
  commitChanges(root, { 'README.md': '# Documentation\n' })
  commitChanges(root, { '.gitignore': 'ignored.rs\n/target\n', 'src/lib.rs': 'pub mod new;\n' })
  writeFileSync(join(root, 'README.md'), '# Edited, not staged\n')
  writeFileSync(join(root, 'src', 'new.rs'), '#[cfg(windows)]\npub fn added() {}\n')
  writeFileSync(join(root, 'ignored.rs'), 'fn ignored() {}\n')
  const change = quickChange(root, gitEnvironment())
  assert.deepEqual(change.paths.sort(), ['.gitignore', 'README.md', 'src/lib.rs', 'src/new.rs'])
  assert.match(change.diff, /\+#\[cfg\(windows\)\]/)
  assert.match(change.diff, /\+# Edited, not staged/)
  assert.doesNotMatch(change.diff, /fn ignored/)
  assert.equal(windowsSensitive(change.paths, change.diff), true)
  // `.gitignore` is an unknown path, so the planned run is every quick check.
  const [unknown] = plannedChecks(root, 'quick')
  assert.ok(unknown.includes('node scripts/dev/cargo-tests.mjs lib'), unknown.join())
  git(root, 'update-ref', 'refs/remotes/origin/main', git(root, 'rev-parse', 'HEAD'))
  const [steps] = plannedChecks(root, 'quick')
  assert.ok(steps.includes('node scripts/dev/cargo-tests.mjs lib new'), steps.join())
  assert.ok(steps.includes('cargo check --all-targets --all-features --locked --target x86_64-pc-windows-gnu'), steps.join())
  assert.equal(steps.some(step => step.includes('test:')), false, steps.join())
  git(root, 'update-ref', '-d', 'refs/remotes/origin/main')
  assert.equal(quickChange(root, gitEnvironment()).paths, null)
  // Untracked files alone still form a diff that starts at a file header.
  git(root, 'update-ref', 'refs/remotes/origin/main', git(root, 'rev-parse', 'HEAD'))
  git(root, 'checkout', '--quiet', '--', 'README.md')
  const untracked = quickChange(root, gitEnvironment())
  assert.deepEqual(untracked.paths, ['src/new.rs'])
  assert.match(untracked.diff, /^diff --git /)
  const docs = join(root, 'untracked.diff')
  writeFileSync(docs, untracked.diff)
  const checked = spawnSync(process.execPath, [repoPath('scripts/check/check-docstrings.mjs'), '--diff-file', docs], { cwd: root, encoding: 'utf8' })
  assert.equal(checked.status, 1, checked.stdout + checked.stderr)
  assert.match(checked.stdout + checked.stderr, /Missing: src\/new.rs:2 added/)
  assert.doesNotMatch(checked.stderr, /Malformed/, checked.stderr)
}))

for (const noPrefix of [false, true]) {
  test(`quick checks route untracked Rust with diff.noprefix=${noPrefix}`, () => fixture(root => {
    git(root, 'update-ref', 'refs/remotes/origin/main', git(root, 'rev-parse', 'HEAD'))
    git(root, 'config', 'diff.noprefix', String(noPrefix))
    mkdirSync(join(root, 'src'))
    mkdirSync(join(root, 'docs'))
    writeFileSync(join(root, 'docs', 'guard.md'), '#[cfg(windows)]\n')
    const rust = join(root, 'src', 'Path.rs')
    writeFileSync(rust, 'pub fn count() -> usize { 1 }\n')
    const [ordinary] = plannedChecks(root, 'quick')
    assert.equal(ordinary.includes(windowsCheck), false)

    writeFileSync(rust, '#[cfg(windows)]\npub fn count() -> usize { 1 }\n')
    const [guarded] = plannedChecks(root, 'quick')
    assert.equal(guarded.filter(step => step === windowsCheck).length, 1)
  }))
}
