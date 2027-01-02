import { expect, test } from 'vitest'
import { marker } from './conditional-peer'
export * as relay from './barrel'
export * as same from './helper.ts'
export * from './additional'
export { marker as exportedMarker } from './conditional-peer'

test('mixed static links control', () => expect(marker).toBe(170))
