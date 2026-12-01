import { expect, test } from 'vitest'
import './barrel'

test('glob retains direct test', () => {
  const modules = import.meta.glob<{ ready: boolean }>('./glob-setup.ts', { eager: true })
  expect(modules['./glob-setup.ts']?.ready).toBe(true)
})
