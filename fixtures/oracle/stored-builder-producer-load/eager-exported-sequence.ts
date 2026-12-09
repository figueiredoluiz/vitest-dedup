// An untracked read of the API keeps this module's receivers out of sight; it exports its
// sequence-selected builder and calls it when the module is loaded.
import { expect, test } from 'vitest'

void [test]
export const run = (0, test.extend({}))

run('exported producer setup', () => expect(12).toBe(12))
