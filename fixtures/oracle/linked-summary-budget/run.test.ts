import { test } from 'vitest'
import { run as first } from './first'
import { run as second } from './second'

first('first helper', () => {})
second('second helper', () => {})
test('direct control', () => {})
