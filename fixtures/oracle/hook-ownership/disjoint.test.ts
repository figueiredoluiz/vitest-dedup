import { beforeEach, describe, expect, test } from 'vitest'

let ready = 0
describe('first owner', () => {
  beforeEach(() => { ready = 1 })
  test('first', () => { expect(ready).toBe(1) })
})
describe('second owner', () => {
  beforeEach(() => { ready = 1 })
  test('second', () => { expect(ready).toBe(1) })
})
