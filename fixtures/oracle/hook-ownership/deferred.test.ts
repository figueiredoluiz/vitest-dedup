import { beforeEach, expect, test } from 'vitest'

let ready = 0
const methods = {
  map(callback: () => void) { return callback },
  forEach(callback: () => void) { return callback },
}
methods.map(() => { beforeEach(() => { ready = 1 }) })
methods.forEach(() => { beforeEach(() => { ready = 1 }) })
test('first', () => { expect(1).toBe(1) })
test('second', () => { expect(1).toBe(1) })
test('not installed', () => { expect(ready).toBe(0) })
