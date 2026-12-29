import { describe, expect, test } from 'vitest'
import { installWithHook } from './runner'

describe('plain', () => {
  installWithHook()
  test('caller', () => { expect(2).toBe(2) })
})
describe('empty', () => {
  describe('nested', () => {
    installWithHook()
    test('caller', () => { expect(2).toBe(2) })
  })
})
