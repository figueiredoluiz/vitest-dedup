// An untracked read of the API keeps this module's receivers out of sight; its plain builder
// still registers a test when the module is loaded.
import { expect, test } from 'vitest'

void [test]
const run = test.extend({})

run('plain producer setup', () => expect(5).toBe(5))
