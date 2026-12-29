// RECALL positive -- an imported runner that registers a hook, called inside suites.
//
// A hook registered inside a suite governs every test in that suite. Its proved effective
// owner and primitive overwrite allow both expanded `reads` tests to participate under
// equivalent lifecycle contexts.
//
// Load-bearing: make the overwrite accumulate instead and the comparison remains uncertain.
import { describe } from 'vitest'
import { install } from './runner'

describe('a', () => {
  install()
})

describe('b', () => {
  install()
})
