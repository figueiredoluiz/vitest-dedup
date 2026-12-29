import { aroundEach, expect, test } from 'vitest'
import { install } from './runner'

let ready = 0
aroundEach(async (run) => {
  ready = 1
  await run()
  ready = 0
})
install()
test('caller', () => { expect(ready).toBe(1) })
