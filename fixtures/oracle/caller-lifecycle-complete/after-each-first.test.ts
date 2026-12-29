import { afterEach, expect, test } from 'vitest'
import { install } from './runner'

let ready = 0
afterEach(() => { ready = 1 })
test('first observation', () => { expect(ready).toBe(0) })
test('later observation', () => { expect(ready).toBe(1) })
install()
