// Type queries name the API without reading it at runtime: the stored builder keeps its proof.
import { expect, test, vi } from 'vitest'

type Api = typeof test
type Mock = typeof vi

const run = test.extend({})
run('stored', () => expect(1).toBe(1))

test('direct left', () => expect(2).toBe(2))
test('direct right', () => expect(2).toBe(2))
