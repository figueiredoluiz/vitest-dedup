import { beforeEach, describe, expect, test, vi } from 'vitest'

let ready = 0
export function installScoped() {
  describe('inside helper', () => {
    beforeEach(() => { ready = 1 })
    test('inside first', () => { expect(ready).toBe(1) })
    test('inside again', () => { expect(ready).toBe(1) })
  })
  test('outside first', () => { expect(2).toBe(2) })
  test('outside again', () => { expect(2).toBe(2) })
}

export function installScopedReset() {
  describe('inside reset', () => {
    beforeEach(() => { vi.clearAllMocks() })
    test('inside control', () => { expect(1).toBe(1) })
  })
}
