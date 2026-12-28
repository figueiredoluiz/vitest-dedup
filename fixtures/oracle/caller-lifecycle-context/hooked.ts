import { beforeAll, expect, test } from 'vitest'

let ready = 0
export function installHooks() {
  beforeAll(() => { ready = 1 })
  test('first', () => { expect(ready).toBe(1) })
  test('second', () => { expect(ready).toBe(1) })
}
