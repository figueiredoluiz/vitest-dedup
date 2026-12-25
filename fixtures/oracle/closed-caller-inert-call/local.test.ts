import { expect, test } from 'vitest'

/** The same module supplies the wrapper and its caller setup. */
function register() {
  test('expanded', () => expect(1).toBe(1))
}
/** The caller's inert statement cannot enter the helper's setup fingerprint. */
function prepare() {}
prepare()
register()
test('direct', () => expect(1).toBe(1))
