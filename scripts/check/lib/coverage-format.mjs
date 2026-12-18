/** Align numeric coverage columns without changing their values. */
export const pad = (value, width) => String(value).padStart(width)
/** Render a percentage without throwing when the report did not supply one. */
export const pct = (value) => (Number.isFinite(value) ? value.toFixed(2) : String(value))
