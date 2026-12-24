import { vi } from 'vitest'

// Handing the mocking receiver to other modules keeps its effects unproved.
export { vi }
export { register } from './runner'
