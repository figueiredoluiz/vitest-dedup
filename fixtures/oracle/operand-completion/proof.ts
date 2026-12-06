import { imported as importedValue } from './value'

const literal = 7
const initialized = literal
const fromImport = importedValue
const callable = (value = missing()) => value

let early = false
try { readLater() } catch (error) { early = error instanceof ReferenceError }
const later = 7
/** Read a binding whose declaration can be bypassed by a hoisted invocation. */
function readLater() {
  const earlyRead = later
  return earlyRead
}

let skipped = false
switch (1) {
  case 0: const branch = 7; break
  case 1:
    try { const branchRead = branch } catch (error) { skipped = error instanceof ReferenceError }
}

export const observed = [initialized, fromImport, typeof callable, early, skipped]
