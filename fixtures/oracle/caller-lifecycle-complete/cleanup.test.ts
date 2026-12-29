import { beforeEach, expect, test } from 'vitest'
import { install } from './runner'

let ready = 0
beforeEach(() => {
  ready = 1
  return () => { ready = 0 }
})
install()
test('caller', () => { expect(ready).toBe(1) })
