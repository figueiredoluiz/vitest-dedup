import { test } from 'vitest'

if (true) {
  test('selected helper case', () => {})
} else {
  vi.doMock('./unused', () => ({}))
  vi[hoisted](() => {})
}
