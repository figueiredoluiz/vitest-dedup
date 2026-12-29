// Closed hook and test helpers share their caller suite's proved lifecycle context.
import { describe, expect, test } from 'vitest'
import { reexported } from './barrel'
import { closed, open } from './setup'

describe('control', () => {
  closed()
  reexported()
  open()
  test('stays comparable', () => {
    expect(1).toBe(1)
  })
})
