/** Registers only when Vitest's run condition is met. */
export function wrap(api) {
  return api.runIf(true)
}
