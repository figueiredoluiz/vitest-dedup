import { beforeEach, expect, test } from 'vitest'

export function install() {
  test('helper first', () => { expect(1).toBe(1) })
  test('helper again', () => { expect(1).toBe(1) })
}

let ready = 0
export function installWithHook() {
  beforeEach(() => { ready = 1 })
  test('hook helper first', () => { expect(ready).toBe(1) })
  test('hook helper again', () => { expect(ready).toBe(1) })
}

export function nested() { installWithHook() }

export function make() {
  return { run: () => {
    beforeEach(() => { ready = 1 })
    test('returned first', () => { expect(ready).toBe(1) })
    test('returned again', () => { expect(ready).toBe(1) })
  } }
}
