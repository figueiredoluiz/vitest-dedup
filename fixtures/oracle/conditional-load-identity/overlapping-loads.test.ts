import './first-conditional-relay'
import './second-conditional-relay'
import { expect, test } from 'vitest'

test('overlapping own case', () => expect([3]).toContain(3))
