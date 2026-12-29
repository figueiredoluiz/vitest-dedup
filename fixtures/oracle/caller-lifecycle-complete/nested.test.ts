import { describe, expect, test } from 'vitest'
import { nested } from './runner'

describe('owner', () => {
  nested()
  test('caller', () => { expect(2).toBe(2) })
})
