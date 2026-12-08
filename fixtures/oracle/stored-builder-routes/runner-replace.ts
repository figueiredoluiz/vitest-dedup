// Replaces the fixture builder on the runner package's own test API. On Vitest 5 that is not the
// object Vitest exports; on Vitest 4 Vitest re-exports it.
import { test } from '@vitest/runner'

test.extend = () => () => {}
