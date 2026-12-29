import { beforeEach, describe, expect, test } from 'vitest'

let ready = 0
function install() {
  beforeEach(() => { ready = 1 })
  test('helper first', () => { expect(1).toBe(1) })
  test('helper again', () => { expect(1).toBe(1) })
}
describe('first', () => {
  beforeEach(() => { ready = 1 })
  beforeEach(() => { ready = 1 })
  install()
  test('caller', () => { expect(1).toBe(1) })
})
describe('second', () => {
  beforeEach(() => { ready = 1 })
  beforeEach(() => { ready = 1 })
  install()
  test('caller', () => { expect(1).toBe(1) })
})
