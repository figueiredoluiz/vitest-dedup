import { beforeEach, expect, test } from 'vitest'
import { install, make } from './runner'

let ready = 0
beforeEach(() => { ready = 1 })

function local() {
  test('local', () => { expect(1).toBe(1) })
}

install()
local()
const cases = make()
cases.run()
test('direct', () => { expect(1).toBe(1) })
test('state', () => { expect(ready).toBe(1) })
