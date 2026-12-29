import { beforeEach, describe, expect, test } from 'vitest'
import { install } from './runner'

let ready = 0
describe('left', () => {
  beforeEach(() => { ready = 1 })
  install()
  test('left value', () => { expect(ready).toBe(1) })
})
describe('right', () => {
  beforeEach(() => { ready = 2 })
  install()
  test('right value', () => { expect(ready).toBe(2) })
})
