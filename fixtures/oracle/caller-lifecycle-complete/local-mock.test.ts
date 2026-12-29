import { afterEach, describe, expect, test, vi } from 'vitest'

const mock = vi.fn(() => 7)
function installLocal() {
  test('helper first', () => { mock(); expect(mock).toHaveBeenCalledTimes(1) })
  test('helper again', () => { mock(); expect(mock).toHaveBeenCalledTimes(1) })
}
describe('scoped history', () => {
  afterEach(() => { vi.clearAllMocks() })
  installLocal()
  test('caller', () => { mock(); expect(mock).toHaveBeenCalledTimes(1) })
})
