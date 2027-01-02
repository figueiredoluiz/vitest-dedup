import { expect, test } from 'vitest'
export * as first from './conditional'
export * as repeated from './conditional.ts'
export * as second from './conditional-peer'
import './helper'

test('left conditional control', () => expect(170).toBe(170))
test('right conditional control', () => expect(170).toBe(170))
