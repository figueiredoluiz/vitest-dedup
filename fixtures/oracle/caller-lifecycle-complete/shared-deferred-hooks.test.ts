import { aroundEach, beforeEach, describe, expect, test } from 'vitest'

let ready = 0
function install() {
  aroundEach(async (run) => { await run() })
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
describe('unrelated', () => {
  test('ordinary control', () => { expect(2).toBe(2) })
})
