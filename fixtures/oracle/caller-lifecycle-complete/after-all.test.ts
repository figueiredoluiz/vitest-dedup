import { afterAll, expect, test } from 'vitest'
import { install } from './runner'

let ready = 0
afterAll(() => { ready = 1 })
install()
test('caller', () => { expect(ready).toBe(0) })
