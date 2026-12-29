import { beforeEach, describe, expect, test } from 'vitest'
import { install } from './runner'

let ready = 0
describe('first', () => {
  beforeEach(() => { ready = 1 })
  describe('inner', () => {
    beforeEach(() => { ready = 2 })
    install()
    test('reads', () => { expect(ready).toBeDefined() })
    test('actual value', () => { expect(ready).toBe(2) })
  })
})
describe('second', () => {
  describe('inner', () => {
    beforeEach(() => { ready = 1 })
    install()
    test('reads', () => { expect(ready).toBeDefined() })
    test('actual value', () => { expect(ready).toBe(1) })
  })
  beforeEach(() => { ready = 2 })
})
