import { expect, test, vitest as tools } from 'vitest'

/** Supply a duplicate pair when invoked twice by the caller. */
export function register(title: string) {
  test(title, () => expect(1 + 1).toBe(2))
}
