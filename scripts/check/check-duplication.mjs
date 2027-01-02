#!/usr/bin/env node
// Code-duplication ratchet. Measures copy-paste duplication with jscpd and fails when it gets
// worse than the recorded number.
//
// ## The destination
//
// The owner's bar is **below 1%**. Nothing measured it until this script existed, and the first
// measurement was nowhere near 1%: a gate pinned at 1% on day one would have been red on its
// first run, and a gate that is red on arrival gets ignored -- which is worse than no gate,
// because it also teaches everyone that this number does not matter.
//
// The enforced ceilings live in `THRESHOLDS`, separately from `TARGET_PERCENTAGE`. Consult those
// values rather than historical measurements when deciding what the gate permits today.
//
// So this is a ratchet: the threshold is the measured value, the gate fails when the number gets
// worse, and tightening it is a deliberate one-line edit to `THRESHOLDS`. The target is recorded
// next to each number so the ratchet has a direction and so nobody mistakes the current value for
// the goal; the de-duplication work itself is tracked separately from this ratchet.
//
// ## Scope, which is the substance of this gate
//
// A duplication percentage is only as meaningful as the set of files it is measured over. Three
// decisions, each argued because each one moves the number a lot:
//
// **`fixtures/` is excluded.** Not a convenience -- counting it would make the number
// meaningless. The fixture corpus is built out of deliberately near-identical twins: that is the
// entire design. `not-duplicates-*` fixtures exist precisely to be one edit away from their
// positive counterpart. Measuring duplication there
// measures how well the corpus was written, in the wrong direction, and no action could ever
// follow from the number. `examples/` is excluded for the same reason.
//
// **`#[cfg(test)] mod tests` is measured as its own scope, not folded into the Rust number.**
// Rust keeps unit tests inline, so `src/` is about half test code by line count, and roughly half
// the duplicated Rust lines were inside those modules. That repetition is partly deliberate:
// this project's testing philosophy prefers an explicit fixture per case over a shared helper
// that hides what the case is, so a test module that reads repetitively is often correct. Folding
// it into one figure produces a number that cannot be acted on -- you cannot tell whether it moved
// because a reporter grew a fourth near-copy of an escaping routine or because someone added
// twelve honest table-driven cases.
//
// jscpd cannot strip those blocks, so `lib/rust-test-modules.mjs` does, by scanning for
// `#[cfg(test)] mod ... { ... }` with comment- and string-aware brace matching, and splitting each
// file into two mirrors under a temporary directory. **What that costs in fidelity**, stated
// plainly:
//
//   1. The mirrors are compacted, so jscpd's line numbers are mirror line numbers. They are
//      translated back through a line map before anything is printed, so the report names real
//      locations -- but if the map were wrong, the numbers would still look plausible. The split
//      asserts a partition invariant (every source line lands in exactly one half) and is unit
//      tested in `lib/rust-test-modules.test.mjs`.
//   2. Removing a block makes the code above and below it adjacent in the token stream, which can
//      in principle manufacture a clone that does not exist in the real file. The gate counts
//      those joins and prints the count for the staged source; it is not a fixed property of
//      the repository.
//   3. `#[cfg(test)]` on non-`mod` items is not stripped and counts as production. See the
//      module header of `lib/rust-test-modules.mjs` for why.
//
// The same production/test split is applied to JavaScript, for symmetry and for the same reason:
// `npm/test/` and the action's suite are large, and their repetition answers a different question.
// Both halves are gated. Excluding test code from the production figure does not mean it stops
// being measured -- it means it stops contaminating a number about `src/`.
//
// **The tool is pinned.** `jscpd@4.0.5`, `--min-tokens 50`, `--min-lines 5`. A floating
// `@latest` would let the threshold drift with someone else's tokenizer, and a threshold that
// moves on its own is not a measurement.
//
// ## This gate asserts a floor on work performed
//
// The repository-wide rule: every gate must assert that the work happened, not only that nothing
// failed. A duplication gate is unusually good at silent success, because
// "0.00% duplication" and "jscpd matched no files" print almost the same way. Two of the original four
// scopes here would have been measured over a *fraction* of their files without this, and it took
// a floor to notice: jscpd defaults to skipping any source over **1000 lines or 100kb**, silently.
// Twelve of this project's 24 Rust files are over 1000 lines. The first measurement of `src/`
// covered 4,494 of 31,204 lines and reported the result as a percentage, with no warning.
//
// So each scope asserts: the report exists; jscpd analyzed **exactly** the files that were staged
// for it (not "at least"); and the staged file and line counts clear a floor. Any of those failing
// is an error, not a 0%.
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '..', '..')

if (Number(process.versions.node.split('.')[0]) < 22) {
  console.error(`this gate needs Node >= 22 for fs.globSync; this is ${process.versions.node}. See package.json's devEngines.`)
  process.exit(2)
}

if (resolve(process.argv[1] ?? '') === resolve(fileURLToPath(import.meta.url))) {
  try {
    const { main } = await import('./lib/duplication-run.mjs')
    main(ROOT)
  } catch (error) {
    console.error(`\nFAIL: duplication gate could not complete a measurement.\n  ${error.message}`)
    process.exit(1)
  }
}
