// An untracked read of the API keeps this module's receivers out of sight; its export registers
// through the plain builder when called.
import { expect, test } from 'vitest'

void [test]
const run = test.extend({})

/** Registers one case through the stored builder. */
export function later() {
  run('plain deferred case', () => expect(6).toBe(6))
}
