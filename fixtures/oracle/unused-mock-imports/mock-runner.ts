import { expect, test, vi } from 'vitest'

/** A deferred mocking use does not execute while this module is imported. */
export function register(title: string) {
  test(title, () => expect(vi.fn()).toBeTypeOf('function'))
}

/** An immutable callback-local alias keeps the same receiver origin. */
export function registerAliased(title: string) {
  test(title, () => {
    const tools = vi
    expect(tools.fn()).toBeTypeOf('function')
  })
}

/** Distinct literal inputs must survive expansion inside mock implementations. */
export function registerValue(title: string, value: number) {
  test(title, () => expect(vi.fn(() => value)()).toBeTypeOf('number'))
}
