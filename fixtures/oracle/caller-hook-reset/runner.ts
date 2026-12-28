import { expect, test } from 'vitest'

export function install() {
  test('first', () => { expect(1).toBe(1) })
  test('second', () => { expect(1).toBe(1) })
}

export function make() {
  return { run: () => test('returned', () => { expect(1).toBe(1) }) }
}
