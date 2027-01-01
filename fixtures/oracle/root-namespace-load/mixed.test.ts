import { expect, test } from 'vitest'
export * as fixture from './helper'
import './additional'

test('left mixed control', () => expect(168).toBe(168))
test('right mixed control', () => expect(168).toBe(168))
