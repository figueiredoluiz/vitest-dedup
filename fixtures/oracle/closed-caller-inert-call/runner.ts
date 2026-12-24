import { expect, test } from 'vitest'

/** Register the same body under an owned title for caller-context checks. */
export function register(title: string) {
  test(title, () => expect(1).toBe(1))
}
