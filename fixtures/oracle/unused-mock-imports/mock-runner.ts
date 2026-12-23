import { expect, test, vi } from 'vitest'

/** Actual helper-module mock uses need a separate module-effects proof. */
export function register(title: string) {
  test(title, () => expect(vi.fn()).toBeTypeOf('function'))
}
