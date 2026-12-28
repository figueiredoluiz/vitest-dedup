import { expect, test } from 'vitest'

export function install() {
  test('imported', () => { expect(1).toBe(1) })
}

export function make() {
  return { run: () => test('returned', () => { expect(1).toBe(1) }) }
}
