import { expect, test } from 'vitest'

let observed = 0
const original = Array.prototype[Symbol.iterator]
/** Even a literal array dispatches through its possibly replaced iterator. */
function prepare() {
  for (const value of [1]) { 1 }
}
Array.prototype[Symbol.iterator] = function () {
  observed++
  return original.call(this)
}
try {
  prepare()
} finally {
  Array.prototype[Symbol.iterator] = original
}
test('iteration invokes user code', () => expect(observed).toBe(1))
test('iterator is restored', () => expect(Array.prototype[Symbol.iterator]).toBe(original))
