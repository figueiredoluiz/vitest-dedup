import { beforeEach, expect, test } from 'vitest'
import { make } from './runner'

let ready = 0
beforeEach(() => { ready = 1 })
const cases = make()
cases.run()
cases.run()
test('caller', () => { expect(ready).toBe(1) })
