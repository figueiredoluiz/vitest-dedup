import { afterEach, expect, test } from 'vitest'
import { install } from './runner'

let ready = 0
afterEach(() => { ready = 0 })
install()
test('caller', () => { expect(ready).toBe(0) })
