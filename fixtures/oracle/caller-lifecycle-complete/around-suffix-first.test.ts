import { aroundEach, expect, test } from 'vitest'
import { install } from './runner'

let ready = 0
aroundEach(async (run) => { await run(); ready = 1 })
test('first observation', () => { expect(ready).toBe(0) })
test('later observation', () => { expect(ready).toBe(1) })
install()
