import {expect} from 'vitest'
import {check} from './dependency'
/** Registers a test through the imported test alias. */
export function run(value) {
  check(`case ${value}`, () => expect(value).toBe(value))
}
/** Returns a runner that captures the test value. */
export function make(value) {
  return {run: () => check(`case ${value}`, () => expect(value).toBe(value))}
}
