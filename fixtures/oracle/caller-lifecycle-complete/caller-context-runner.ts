import { afterEach, beforeEach } from 'vitest'

let ready = 0
export function before() { beforeEach(() => { ready = 1 }) }
export function after() { afterEach(() => { ready = 1 }) }
