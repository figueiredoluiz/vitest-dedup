#!/usr/bin/env node
// Writes generated route variants for the loop, registration and stored-builder oracle cases.
//
// The positive is a loop over a `const` array registering a test once per element. Each variant
// applies one route through which that count stops holding, or may stop holding: the array is
// written, the binding redeclared, the loop runs before the declaration initializes, the
// iteration built-in is replaced, or the callback never runs its body. The collection oracle
// judges each file against `fixtures/oracle/loop-routes/expected.json`: Vitest's count and the
// analyzer's either agree or the analyzer refuses the file.
//
// The stored-builder case registers through a fixture builder beside a direct duplicate pair.
// Target routes replace `test.extend` before the builder is obtained, so Vitest collects only
// the pair; neighbour routes leave the builder intact. Project import routes also test inline use.
//
// Usage: node scripts/dev/route-variants.mjs [--registration | --stored-builder] [out-dir].
// Without a flag it rewrites the loop case.
// `route-variants.test.mjs` fails when the committed files differ from what this writes.
import { mkdirSync, readdirSync, rmSync, writeFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '..', '..')

/** The case directory, relative to the checkout. */
export const CASE_DIR = 'fixtures/oracle/loop-routes'

/** The registration-value case directory, relative to the checkout. */
export const REGISTRATION_CASE_DIR = 'fixtures/oracle/registration-routes'

const BODY = "test('loop', () => {\n    expect(1).toBe(1)\n  })"
const DECL = 'const rows = [101, 102]'

/** Each iteration form over `rows`, with the built-in it calls. */
const FORMS = {
  forof: { loop: (body) => `for (const row of rows) {\n  ${body}\n}`, builtin: 'Symbol.iterator' },
  foreach: { loop: (body) => `rows.forEach(() => {\n  ${body}\n})`, builtin: "'forEach'" },
  map: { loop: (body) => `rows.map(() => {\n  ${body}\n})`, builtin: "'map'" },
}

/** `text` indented by `depth` levels after its first line. */
const indent = (text, depth) => text.split('\n').join(`\n${'  '.repeat(depth)}`)

/**
 * A replacement of `builtin` that iterates one element for an array holding `rows`'s values and the
 * original for any other. It never names `rows`: a read of it that is not an iteration would refuse
 * the loop on its own, and the variant would no longer test the replacement.
 */
const replaced = (builtin) =>
  `const original = Array.prototype[${builtin}]\n` +
  `/** Iterates one element for an array holding [101, 102], the original otherwise. */\n` +
  `function narrowed(this: unknown[], ...args: unknown[]) {\n` +
  `  const ours = this.length === 2 && this[0] === 101 && this[1] === 102\n` +
  `  return Reflect.apply(original, ours ? [101] : this, args)\n}`

/**
 * The routes, each with the forms it applies to and the file's statements for a form. Every
 * route is one edit away from `control`.
 */
const ROUTES = {
  control: { forms: ['forof', 'foreach', 'map'], body: (f) => [DECL, f.loop(BODY)] },
  push: { forms: ['forof', 'foreach'], body: (f) => [DECL, 'rows.push(3)', f.loop(BODY)] },
  'index-write': { forms: ['forof'], body: (f) => [DECL, 'rows[2] = 3', f.loop(BODY)] },
  'alias-mutates': { forms: ['forof'], body: (f) => [DECL, 'const alias = rows\nalias.pop()', f.loop(BODY)] },
  'let-reassigned': { forms: ['forof'], body: (f) => ['let rows = [101, 102]', 'rows = [101]', f.loop(BODY)] },
  'var-redeclared': { forms: ['forof'], body: (f) => ['var rows = [101, 102]', 'var rows = [101]', f.loop(BODY)] },
  'tdz-try': { forms: ['forof', 'foreach'], body: (f) => [`try {\n  ${indent(f.loop(BODY), 1)}\n} catch {}`, DECL] },
  'tdz-switch': {
    forms: ['forof'],
    body: (f) => ['const k: number = 1', `switch (k) {\n  case 0:\n    ${DECL}\n    break\n  case 1:\n    try {\n      ${indent(f.loop(BODY), 3)}\n    } catch {}\n}`],
  },
  'tdz-class-static': { forms: ['forof'], body: (f) => [`class Register {\n  static {\n    try {\n      ${indent(f.loop(BODY), 3)}\n    } catch {}\n  }\n}`, DECL] },
  'builtin-assigned': { forms: ['forof', 'foreach', 'map'], body: (f) => [DECL, `${replaced(f.builtin)}\nArray.prototype[${f.builtin}] = narrowed as never`, f.loop(BODY)] },
  'builtin-defined': { forms: ['forof', 'foreach'], body: (f) => [DECL, `${replaced(f.builtin)}\nObject.defineProperty(Array.prototype, ${f.builtin}, { value: narrowed })`, f.loop(BODY)] },
  'builtin-destructured': { forms: ['forof', 'foreach'], body: (f) => [DECL, `${replaced(f.builtin)}\nconst { prototype } = Array\nprototype[${f.builtin}] = narrowed as never`, f.loop(BODY)] },
  'generator-callback': { forms: ['foreach', 'map'], body: (f) => [DECL, f.loop(BODY).replace('() => {', 'function* () {')] },
  'async-generator-callback': { forms: ['foreach'], body: (f) => [DECL, f.loop(BODY).replace('() => {', 'async function* () {')] },
}

/** The variant files, by name, in a stable order. */
export function variants() {
  const files = {}
  for (const [route, { forms, body }] of Object.entries(ROUTES)) {
    for (const form of forms) {
      const statements = body(FORMS[form])
      files[`${form}--${route}.test.ts`] =
        `// Generated by scripts/dev/route-variants.mjs (route ${route}, form ${form}); do not edit.\n` +
        `import { test, expect } from 'vitest'\n\n${statements.join('\n\n')}\n\ntest('twin', () => {\n  expect(1).toBe(1)\n})\n`
    }
  }
  return files
}

const REGISTRATION_FORMS = {
  direct: { source: "import { test } from 'vitest'", call: 'test' },
  'plain-alias': { source: "import { plain as register } from './values'", call: 'register' },
  'exported-alias': { source: "import { exported as register } from './values'", call: 'register' },
  namespace: {
    source: "import * as values from './values'",
    call: 'values.exported',
    right: "values['exported']",
  },
  'nested-result': { source: "import { nested as register } from './values'", call: 'register' },
  closed: {
    source: "import { test } from 'vitest'\nimport { closed as register } from './values'",
    call: 'register',
    control: "test('closed control', () => expect('control').toBe('control'))\n",
  },
  opaque: { source: "import { opaque as register } from './values'", call: 'register' },
}

/** Render one test pair through each registration form, with a direct test in the closed case. */
export function registrationVariants() {
  return Object.fromEntries(Object.entries(REGISTRATION_FORMS).map(([form, { source, call, right = call, control = '' }]) => [
    `${form}.test.ts`,
    `// Generated by scripts/dev/route-variants.mjs --registration; do not edit.\n` +
      `import { expect } from 'vitest'\n${source}\n\n` +
      `${call}('${form} left', () => expect('${form}').toBe('${form}'))\n` +
      `${right}('${form} right', () => expect('${form}').toBe('${form}'))\n` +
      control,
  ]))
}

/** The stored-builder case directory, relative to the checkout. */
export const STORED_BUILDER_CASE_DIR = 'fixtures/oracle/stored-builder-routes'

/** The two capture forms: the sequence admission and the plain fixture-extension origin. */
const CAPTURES = { sequence: '(0, test.extend({}))', plain: 'test.extend({})' }

const INLINE_BUILDER_ROUTES = new Set([
  'neutral-import', 'neutral-dynamic-import', 'replacing-import', 'replacing-dynamic-import',
])

const INLINE_LOOP_REGISTRATIONS = `for (let i = 0; i < 0; i++) {
  test.extend({})('empty loop', () => expect(1).toBe(1))
}

for (let i = 0; i < 1; i++) {
  test.extend({})('positive loop', () => expect(1).toBe(1))
}

for (let i = 0; i < Math.max(1, 2); i++) {
  test.extend({})('unproved loop', () => expect(1).toBe(1))
}`

/** Builder statements for the stored forms and the inline form on project import routes. */
function builderForms(route) {
  const stored = Object.entries(CAPTURES).map(([form, capture]) =>
    [form, `const run = ${capture}\nrun('stored', () => expect(1).toBe(1))`])
  if (INLINE_BUILDER_ROUTES.has(route)) {
    stored.push(['inline', "test.extend({})('inline', () => expect(1).toBe(1))"])
  }
  if (route === 'replacing-import') stored.push(['inline-loops', INLINE_LOOP_REGISTRATIONS])
  return stored
}

const NOOP_BUILDER = '() => () => {}'

/**
 * Statements placed before (`before`) or after (`after`) the stored call, and extra imports.
 * Target routes replace the builder before capture; neighbour routes leave it intact.
 */
const BUILDER_ROUTES = {
  control: { kind: 'control' },
  assigned: { kind: 'target', before: `test.extend = ${NOOP_BUILDER}` },
  'computed-key': { kind: 'target', before: `test['extend'] = ${NOOP_BUILDER}` },
  'define-property': { kind: 'target', before: `Object.defineProperty(test, 'extend', { value: ${NOOP_BUILDER} })` },
  'object-assign': { kind: 'target', before: `Object.assign(test, { extend: ${NOOP_BUILDER} })` },
  'reflect-set': { kind: 'target', before: `Reflect.set(test, 'extend', ${NOOP_BUILDER})` },
  'define-getter': { kind: 'target', before: `test.__defineGetter__('extend', () => ${NOOP_BUILDER})` },
  'define-getter-computed': { kind: 'target', before: `test['__defineGetter__']('extend', () => ${NOOP_BUILDER})` },
  'dynamic-import': { kind: 'target', before: `const { test: other } = await import('vitest')\nother.extend = ${NOOP_BUILDER}` },
  'import-actual': {
    kind: 'target',
    imports: "import { vi } from 'vitest'",
    before: `const { test: other } = await vi.importActual<typeof import('vitest')>('vitest')\nother.extend = ${NOOP_BUILDER}`,
  },
  'project-namespace': { kind: 'target', imports: "import * as helper from './project-reexport'", before: `helper.other.extend = ${NOOP_BUILDER}` },
  'nul-namespace': { kind: 'target', imports: "import * as nul from './nul-export'", before: `nul['\\0other'].extend = ${NOOP_BUILDER}` },
  'project-named': { kind: 'target', imports: "import { other } from './project-reexport'", before: `other.extend = ${NOOP_BUILDER}` },
  'replacing-import': { kind: 'target', imports: "import './replace-extend'" },
  'replacing-dynamic-import': { kind: 'target', before: "await import('./replace-extend')" },
  'replacing-relay': { kind: 'target', imports: "import './relay-replace'" },
  'conditional-alias': {
    kind: 'target',
    imports: "import './replace-extend'",
    after: "const either = Math.random() < 2 ? run : run\neither('aliased', () => expect(3).toBe(3))",
  },
  'replacing-glob': { kind: 'target', before: "void import.meta.glob('./replace-extend.ts', { eager: true })" },
  'const-alias': { kind: 'target', before: `const alias = test\nalias.extend = ${NOOP_BUILDER}` },
  namespace: { kind: 'target', imports: "import * as vitest from 'vitest'", before: `vitest.test.extend = ${NOOP_BUILDER}` },
  'called-patch': { kind: 'target', before: `/** Replaces the fixture builder. */\nfunction patch() {\n  test.extend = ${NOOP_BUILDER}\n}\npatch()` },
  'spy-on': { kind: 'target', imports: "import { vi } from 'vitest'", before: `vi.spyOn(test, 'extend').mockImplementation(${NOOP_BUILDER})` },
  'api-global': { kind: 'target', before: `__vitest_index__.test.extend = ${NOOP_BUILDER}` },
  'api-global-member': { kind: 'target', before: `globalThis.__vitest_index__.test.extend = ${NOOP_BUILDER}` },
  'chained-import-actual': { kind: 'target', imports: "import { vi } from 'vitest'", before: "await vi.useRealTimers().importActual('./replace-extend')" },
  'reflected-api-global': { kind: 'target', before: `Reflect.get(globalThis, '__vitest_index__').test.extend = ${NOOP_BUILDER}` },
  'reached-global-object': { kind: 'target', before: `const key = '__vitest_index__'\nglobalThis.globalThis[key].test.extend = ${NOOP_BUILDER}` },
  'type-query-read': { kind: 'target', imports: "import './replace-extend'", after: 'type Run = typeof run' },
  'project-import-actual': { kind: 'target', imports: "import { vi } from 'vitest'", before: "await vi.importActual('./replace-extend')" },
  'unrelated-object': { kind: 'neighbour', before: `const other = { extend: 1 }\nother.extend = 2` },
  'after-call': { kind: 'neighbour', after: `test.extend = ${NOOP_BUILDER}` },
  'uncalled-patch': { kind: 'neighbour', before: `/** Replaces the fixture builder. */\nfunction patch() {\n  test.extend = ${NOOP_BUILDER}\n}\nvoid patch` },
  'dead-branch': { kind: 'neighbour', before: `if (false) {\n  test.extend = ${NOOP_BUILDER}\n}` },
  'builder-property': { kind: 'neighbour', before: "Object.defineProperty(test.extend, 'marker', { value: 1 })" },
  'neutral-import': { kind: 'neighbour', imports: "import './neutral'" },
  'inline-type-import': { kind: 'neighbour', imports: "import { type Replaced } from './replace-extend'" },
  'neutral-dynamic-import': { kind: 'neighbour', before: "await import('./neutral')" },
  'neutral-namespace': { kind: 'neighbour', imports: "import * as neutral from './neutral'", before: 'void neutral.neutral' },
  'builtin-import': { kind: 'neighbour', imports: "import { sep } from 'node:path'", before: 'void sep' },
  'runner-replace': { kind: 'neighbour', imports: "import './runner-replace'" },
  'framework-barrel': { kind: 'neighbour', imports: "import { expect as barrelExpect } from './framework-barrel'", before: 'void barrelExpect' },
  'mock-helpers': {
    kind: 'neighbour',
    imports: "import { vi } from 'vitest'",
    before: 'const spy = vi.fn()\nvi.useFakeTimers()\nvi.useRealTimers()\nvoid vi.mocked(spy)',
  },
  'type-only-globals': { kind: 'neighbour', before: 'const call = (cb: Function) => cb()\nvoid call\nvoid globalThis.setTimeout' },
  'object-spy': { kind: 'neighbour', imports: "import { vi } from 'vitest'", before: "const other = { run() {} }\nvi.spyOn(other, 'run')" },
}

/** Each builder route through its applicable forms, with a direct duplicate pair in every file. */
export function storedBuilderVariants() {
  const files = {}
  for (const [route, { kind, imports, before, after }] of Object.entries(BUILDER_ROUTES)) {
    for (const [form, registration] of builderForms(route)) {
      const statements = [
        before,
        registration,
        after,
        "test('direct left', () => expect(2).toBe(2))\ntest('direct right', () => expect(2).toBe(2))",
      ].filter(Boolean)
      files[`${form}--${route}.test.ts`] =
        `// Generated by scripts/dev/route-variants.mjs --stored-builder (route ${route}, ${kind}, form ${form}); do not edit.\n` +
        `import { expect, test } from 'vitest'\n${imports ? `${imports}\n` : ''}\n${statements.join('\n\n')}\n`
    }
  }
  return files
}

/** The route kind of each stored-builder variant file. */
export function storedBuilderKinds() {
  return Object.fromEntries(Object.entries(BUILDER_ROUTES).flatMap(([route, { kind }]) =>
    builderForms(route).map(([form]) => [`${form}--${route}.test.ts`, kind])))
}

/** Rewrites the variant files under `out`, leaving `expected.json` and any other file alone. */
export function write(out, files = variants()) {
  mkdirSync(out, { recursive: true })
  for (const name of readdirSync(out)) if (name.endsWith('.test.ts')) rmSync(join(out, name))
  for (const [name, text] of Object.entries(files)) writeFileSync(join(out, name), text)
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const cases = new Map([
    ['--registration', [registrationVariants, REGISTRATION_CASE_DIR]],
    ['--stored-builder', [storedBuilderVariants, STORED_BUILDER_CASE_DIR]],
  ])
  const flagged = cases.get(process.argv[2])
  const [generate, caseDir] = flagged ?? [variants, CASE_DIR]
  const files = generate()
  const out = resolve(process.argv[flagged ? 3 : 2] ?? join(ROOT, caseDir))
  write(out, files)
  console.log(`${Object.keys(files).length} variants in ${out}`)
}
