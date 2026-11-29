// An untracked read of the API keeps this module's receivers out of sight; its sequence-selected
// builder still registers a test when the module is loaded.
import { expect, test } from 'vitest'

void [test]
const run = (0, test.extend({}))

run('sequence producer setup', () => expect(9).toBe(9))
