import { aroundEach, expect, test } from 'vitest'
import { install } from './runner'

aroundEach(async (run) => {
  if (true) await run()
})
install()
test('caller', () => { expect(2).toBe(2) })
