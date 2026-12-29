import { beforeEach, describe, expect, test } from 'vitest'

let ready = 0
function install() {
  beforeEach(() => { ready = 1 })
  test('helper first', () => { expect(ready).toBe(1) })
  test('helper again', () => { expect(ready).toBe(1) })
}
describe('direct', () => {
  beforeEach(() => { ready = 1 })
  test('direct first', () => { expect(ready).toBe(1) })
  test('direct again', () => { expect(ready).toBe(1) })
})
describe('helper', () => { install() })
