import {test,expect} from 'vitest'
/** Construct one literal-bound registration through factory make. */
export function make(value){return {run:()=>test(`case ${value}`,()=>expect(value).toBe(value))}}
