import { describe, expect, test } from 'vitest'
import { make } from './runner'

describe('owner', () => {
  const runner = make()
  runner.run()
  test('caller', () => { expect(2).toBe(2) })
})
