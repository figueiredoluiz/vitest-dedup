import { beforeEach, expect, test } from 'vitest'
import { install } from './runner'

let ready = 0
beforeEach(() => { ready = 2 })
install()
test('caller', () => { expect(ready).toBe(2) })
