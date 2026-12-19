import { expect, test } from 'vitest'
import { double } from './helper'
import { double as explicitDouble } from './helper.ts'

test('doubles a number through an extensionless import', () => {
  expect(double(7)).toBe(14)
})

test('doubles a number through an explicit import', () => {
  expect(explicitDouble(7)).toBe(14)
})
