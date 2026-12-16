import { expect, test } from 'vitest'
import { answer as extensionlessAnswer } from './helper'
import { answer } from './helper.ts'
import { answer as nativeAnswer } from './helper.native.ts'

test('calls the default helper', () => {
  expect(extensionlessAnswer()).toBeGreaterThan(0)
})

test('calls the default helper again', () => {
  expect(answer()).toBeGreaterThan(0)
})

test('calls the native helper', () => {
  expect(nativeAnswer()).toBeGreaterThan(0)
})

test('loads the specified runtime files', () => {
  expect(extensionlessAnswer()).toBe(1)
  expect(answer()).toBe(1)
  expect(nativeAnswer()).toBe(2)
})
