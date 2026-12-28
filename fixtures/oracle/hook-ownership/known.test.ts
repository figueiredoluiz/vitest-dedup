import { beforeEach, describe, expect, test } from 'vitest'

let outer = 0
beforeEach(() => { outer = 1 })
beforeEach(() => { outer = 1 })
test('module', () => { expect(outer).toBe(1) })
describe('inner', () => {
  let inner = 0
  beforeEach(() => { inner = 1 })
  beforeEach(() => { inner = 1 })
  test('suite', () => { expect(inner).toBe(1) })
})
