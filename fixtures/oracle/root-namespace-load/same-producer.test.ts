import { expect, test } from 'vitest'
export * as fixture from './helper'
import './helper.ts'

test('same producer control', () => expect(169).toBe(169))
