/** Read Node's LCOV line totals and key each closed record by its normalized source path. */
export function parseLcov(text, normalizePath) {
  const files = new Map()
  let current = null
  let found = 0
  let hit = 0
  for (const line of text.split('\n')) {
    if (line.startsWith('SF:')) {
      current = normalizePath(line.slice(3).trim())
      found = 0
      hit = 0
    } else if (line.startsWith('LF:')) {
      found = Number(line.slice(3))
    } else if (line.startsWith('LH:')) {
      hit = Number(line.slice(3))
    } else if (line.trim() === 'end_of_record' && current !== null) {
      files.set(current, { found, hit, percent: found === 0 ? 0 : (100 * hit) / found })
      current = null
    }
  }
  return files
}
