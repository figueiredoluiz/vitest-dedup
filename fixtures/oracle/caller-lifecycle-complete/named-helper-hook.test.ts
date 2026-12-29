import { beforeEach, describe, expect, test } from 'vitest'

let ready = 0
function reset() { ready = 1 }
function install() {
  beforeEach(reset)
  test('helper first', () => { expect(ready).toBe(1) })
  test('helper again', () => { expect(ready).toBe(1) })
}
describe('owner', () => {
  install()
  test('caller', () => { expect(ready).toBe(1) })
})
