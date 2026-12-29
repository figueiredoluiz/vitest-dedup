import { beforeEach, expect, test, vi } from 'vitest'

const mock = vi.fn(() => 7)
beforeEach(() => { vi.clearAllMocks() })

function installLocal() {
  test('helper first', async () => { await Promise.resolve(); mock(); expect(mock).toHaveBeenCalledTimes(1) })
  test('helper again', async () => { await Promise.resolve(); mock(); expect(mock).toHaveBeenCalledTimes(1) })
}
installLocal()
test('caller', () => { expect(1).toBe(1) })
