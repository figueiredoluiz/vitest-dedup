import { expect, test } from 'vitest'
export * as fixture from './helper.ts?raw'

test('raw root control', () => expect(167).toBe(167))
