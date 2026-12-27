import {expect,test} from 'vitest'
import {wrap} from './wrap'

/** Returns a leaf that registers through the imported transform. */
export function make() {
  return {run: () => wrap(test)('case', () => expect(1).toBe(1))}
}
