import { describe, expect, test } from 'vitest'
import { installWithHook } from './runner'

describe('owner', () => {
  installWithHook()
  test('caller', () => { expect(2).toBe(2) })
})
describe('unrelated', () => {
  test('control first', () => { expect('control').toBe('control') })
  test('control again', () => { expect('control').toBe('control') })
})
