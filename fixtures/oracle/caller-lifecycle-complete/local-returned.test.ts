import { beforeEach, describe, expect, test } from 'vitest'

let ready = 0
function make() {
  return { run: () => {
    beforeEach(() => { ready = 1 })
    test('helper first', () => { expect(ready).toBe(1) })
    test('helper again', () => { expect(ready).toBe(1) })
  } }
}
describe('owner', () => {
  const runner = make()
  runner.run()
  test('caller', () => { expect(ready).toBe(1) })
})
