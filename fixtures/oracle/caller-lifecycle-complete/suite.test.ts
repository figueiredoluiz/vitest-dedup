import { beforeEach, describe, expect, test } from 'vitest'
import { install } from './runner'

let ready = 0
describe('owner', () => {
  beforeEach(() => { ready = 1 })
  install()
  test('caller', () => { expect(ready).toBe(1) })
})
