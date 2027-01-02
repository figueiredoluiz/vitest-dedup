#!/usr/bin/env node
// Recall gate for `fixtures/recall/`.
//
// ---------------------------------------------------------------------------------------------
// Why this exists, and why it is not any of the controls that already did
// ---------------------------------------------------------------------------------------------
//
// This project had two corpus controls and neither one measured recall.
//
//   - `check-duplicates-corpus.mjs` asserts a hand-written expectation per fixture. Excellent at
//     what it does, and every expectation in it was written because someone had already thought of
//     the shape. A rule that never worked for a shape nobody wrote a fixture for is invisible to
//     it, and stays invisible forever.
//   - `run-external-corpus.mjs` asserts *known-positive retention*: previously confirmed true
//     positives must still be reported. That is retention, not recall, and the reason is
//     structural rather than a matter of degree -- **the labels are selected by the detector being
//     evaluated.** A rule can miss every reordered-setup pair, every `.each`-row duplicate, and
//     every `bench` declaration forever while retaining 100% of the exact duplicates it already
//     found. Before this gate, no labelled recall set existed at all.
//
// This gate is that set. `fixtures/recall/manifest.json` enumerates one self-contained case
// directory per rule behaviour, and each case declares three things independently of what the
// binary currently prints:
//
//   `expectedFindings`  behaviour the analyzer supports and must RETAIN.
//   `expectedAbsent`    intentional non-findings that protect precision. Not decoration: a recall
//                       set listing only what must be found cannot catch a rule that starts
//                       over-firing, and over-firing is how a recall number gets improved by
//                       cheating.
//   `knownMisses`       findings believed CORRECT that the analyzer does not produce today. They
//                       count against the recall floor rather than being written down as correct
//                       silence.
//   `knownFalsePositives` findings the analyzer PRODUCES today that are believed WRONG -- the
//                       mirror image of `knownMisses`, for extra-finding defects (a rule firing
//                       where it must stay silent). Listed with a reason, counted against
//                       `knownFalsePositiveBaseline`, asserted PRESENT: the day the finding stops
//                       appearing, the gate fails and demands the entry move to `expectedAbsent`
//                       with the baseline decremented. Without this field a recall case pinning a
//                       known false positive would go red on arrival with nothing to classify it,
//                       and could not be shipped at all.
//   `pending`           a CASE-level marker (reason required) for expectations today's binary
//                       cannot satisfy at all -- an extraction floor of 2 tests over a file the
//                       analyzer cannot yet discover, say. A pending case's assertions become a
//                       one-way ratchet, the same shape as `check-duplicates-corpus.mjs`'s
//                       per-expectation `@vitest-dedup:pending`: while any assertion still fails,
//                       the case holds and is printed; the day every assertion passes, the gate
//                       fails and demands the marker's removal. `expectedTests` must stay a
//                       positive integer even for a pending case -- a case that could never
//                       extract anything would measure nothing, and the floor exists precisely so
//                       that shape is written down instead of worked around.
//
// The judge does not yet read `knownFalsePositives`, `knownMisses` or `pending` per case: the
// deltas they would hold are listed in `next-duplicates-known.json`, and only the manifest-wide
// counts are ratcheted against `knownMissBaseline` and `knownFalsePositiveBaseline`.
//
// ---------------------------------------------------------------------------------------------
// The rule that makes it a barrier: expectations are established, never recorded
// ---------------------------------------------------------------------------------------------
//
// Every expectation in the manifest was derived by reading the case source and the rule that
// governs it, then run against the binary. Where the two disagreed and the binary was judged
// wrong, the manifest records the expectation believed correct and marks the case a known miss.
// A manifest generated from current output would be a snapshot, not an expectation, and would
// ratify today's bugs as the contract -- which is the failure mode `knownMissBaseline` exists to
// make impossible to reach quietly. When a disagreement is fixed, it moves from `knownMisses` to
// `expectedFindings` and the baseline ratchets down.
//
// ---------------------------------------------------------------------------------------------
// Floors on work performed (ss5a)
// ---------------------------------------------------------------------------------------------
//
// The repository-wide rule: every gate must assert a floor on work performed, not only that
// nothing failed. Five separate instances of silent success in this repository, each invisible
// because every assertion was of the form "X did not happen". This gate is a recall
// measurement, which makes it the single easiest place in the repository to score well by
// measuring less -- so it fails when:
//
//   - the manifest holds fewer than `minimumCases` cases (zero included);
//   - a case's directory is missing, or holds no analyzable source file;
//   - a case's run produces no summary record;
//   - a directory under `fixtures/recall/` is not referenced by any case (a case dropped in
//     without a manifest entry must fail, never be silently skipped);
//   - a case extracts a number of tests other than its declared `expectedTests`;
//   - any rule in the analyzer's rule set lacks both a positive and a negative case;
//   - any unordered pair of rules lacks a mixed-coverage entry (`mixedRuleCoverage`): a case
//     where both fire, or a recorded reason the pair cannot co-occur;
//   - the number of cases actually run differs from the number the manifest declares.
//
// The last one is the guard against this file itself: a `continue` added to the case loop for any
// reason would otherwise reduce the measurement silently.
//
// ---------------------------------------------------------------------------------------------
// distinct vs not-compared
// ---------------------------------------------------------------------------------------------
//
// Every case declares `expectedIncomplete`, and it is asserted exactly. `distinct` (compared,
// found different) and `not-compared` (never eligible -- unresolved context) both produce no
// finding, and conflating them is how a rule that silently analyzes nothing passes a precision
// gate. A case whose `expectedAbsent` holds only because its tests were never compared must say
// so, or its silence is worthless as evidence.
// This is the same `summary.incomplete` proxy `check-duplicates-corpus.mjs` uses, and it is usable
// here for the same reason: every case is its own directory and its own run.
import assert from 'node:assert/strict'
import { existsSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { ALL_RULES } from './lib/fixture-directives.mjs'
import { validateManifest } from './lib/recall-manifest.mjs'
import { judgeRecall, knownProblems, strayFindings } from './lib/next-duplicates.mjs'
import { defaultBinary, runAnalyzerJsonl } from './lib/run-analyzer.mjs'

const binary = process.argv[2] ?? defaultBinary()
const root = process.argv[3] ?? 'fixtures/recall'
const KNOWN_PATH = 'scripts/check/next-duplicates-known.json'

// `ALL_RULES` (lib/fixture-directives.mjs) is derived from the verdict table that rejects any
// `@vitest-dedup:expect` naming a rule no verdict admits, so a tenth rule arriving in `Rule::ALL`
// fails THIS gate until it has a positive and a negative recall case, instead of arriving with
// no recall coverage and nothing to say so.

// Each case is judged by `lib/next-duplicates.mjs`'s `judgeRecall`: every expected finding
// reported, every expected absence kept, no other finding, and the declared test count,
// completeness and unresolved count. A delta from that is a failure unless
// `next-duplicates-known.json` lists it with a reason; a listed delta that no longer occurs fails
// too. The corpus-wide floors and the manifest validation stay here.

/**
 * The gate body: structurally validate the manifest (aborting before any run if it cannot be
 * measured), execute every case against the binary, and enforce the recall, precision and
 * work-performed floors over what actually ran. Exits 1 on any failure, printing each one.
 *
 * The binary and corpus root come from argv so the gate is runnable both directly
 * (`node scripts/check/check-recall.mjs [binary] [root]`) and from CI's working directory
 * without arguments.
 */
/** Execute every manifest case against the same owned-record judge. */
function runCases(manifest, { known, consumed, held, totals, failures }) {
  for (const testCase of manifest.cases) {
    const { records } = runAnalyzerJsonl(binary, [join(root, testCase.path), ...(testCase.arguments ?? [])])
    const analyzed = records.find((record) => record.type === 'summary')?.testsAnalyzed
    if (!Number.isInteger(analyzed)) {
      failures.push(`FAIL case ${testCase.name}: the run stated no tests analyzed`)
      continue
    }
    totals.ran += 1
    totals.testsAnalyzed += analyzed
    totals.knownMisses += (testCase.knownMisses ?? []).length
    totals.knownFalsePositivesTotal += (testCase.knownFalsePositives ?? []).length
    for (const finding of strayFindings(records)) {
      failures.push(`FAIL case ${testCase.name}: ${finding.rule} reported a finding, and the judge reads no such rule`)
    }
    const judged = judgeRecall(testCase, records)
    totals.expectedFindings += judged.judged
    for (const failure of judged.failures) {
      const entry = known.find(({ id }) => id === failure.id)
      if (!entry) {
        failures.push(failure.message)
        continue
      }
      consumed.add(entry.id)
      held.push(`${entry.id} -- ${entry.reason}`)
      if (entry.id.startsWith('recall-miss|')) totals.missed += 1
    }
  }
}

/** Keep work counts, known-delta baselines and recall arithmetic independently testable. */
function validateTotals(manifest, totals, failures) {
  if (totals.ran !== manifest.cases.length) {
    failures.push(
      `FAIL: ${totals.ran} of ${manifest.cases.length} manifest case(s) actually ran. A recall ` +
        `figure computed over a subset of the corpus is not the corpus's recall`,
    )
  }
  if (totals.testsAnalyzed === 0) {
    failures.push('FAIL: the whole corpus extracted zero tests; nothing was measured')
  }
  if (totals.knownMisses !== manifest.knownMissBaseline) {
    failures.push(
      `FAIL: ${totals.knownMisses} known miss(es) against a baseline of ${manifest.knownMissBaseline}. ` +
        `The baseline ratchets in one direction: a fix moves an entry to \`expectedFindings\` and ` +
        `decrements it. Raising it to make this gate pass converts a recall gap into the new normal`,
    )
  }
  if (totals.knownFalsePositivesTotal !== manifest.knownFalsePositiveBaseline) {
    failures.push(
      `FAIL: ${totals.knownFalsePositivesTotal} known false positive(s) against a baseline of ` +
        `${manifest.knownFalsePositiveBaseline}. The baseline ratchets in one direction: a fix ` +
        `deletes the entry, leaves the \`expectedAbsent\` matcher behind, and decrements it. ` +
        `Raising it to make this gate pass converts a precision gap into the new normal`,
    )
  }

  // A held miss is a finding the case expects and the analyzer does not report.
  const desired = totals.expectedFindings + totals.knownMisses
  const recall = desired === 0 ? 0 : (totals.expectedFindings - totals.missed) / desired
  if (desired === 0) {
    failures.push('FAIL: no desired findings declared anywhere; recall is undefined, not perfect')
  } else if (recall < manifest.minimumRecall) {
    failures.push(
      `FAIL: recall ${(recall * 100).toFixed(1)}% is below the floor of ` +
        `${(manifest.minimumRecall * 100).toFixed(1)}%`,
    )
  }

  return recall
}

function main() {
  const failures = []
  const manifestPath = join(root, 'manifest.json')
  assert.ok(existsSync(manifestPath), `missing recall manifest at ${manifestPath}`)
  const manifest = JSON.parse(readFileSync(manifestPath, 'utf8'))
  validateManifest(manifest, failures, root)
  // Any structural failure aborts, not only a missing `cases` array. The case loop below
  // dereferences `testCase.expectedFindings` and `testCase.expectedAbsent` unguarded, so a case
  // missing either one used to die with a `TypeError` *before* the diagnosis validateManifest had
  // already collected was ever printed -- the operator got a stack trace naming a line number
  // instead of the list naming the field.
  if (failures.length > 0) {
    for (const failure of failures) console.error(failure)
    console.error(`\n${failures.length} recall manifest failure(s). The corpus was not run.`)
    process.exit(1)
  }

  // Recall deltas from `next-duplicates-known.json`; the corpus gate consumes the others.
  const known = JSON.parse(readFileSync(KNOWN_PATH, 'utf8')).cases.filter(({ id }) => id.startsWith('recall-'))
  for (const problem of knownProblems(known)) failures.push(`FAIL ${problem}`)
  const consumed = new Set()
  const held = []
  const totals = { ran: 0, testsAnalyzed: 0, expectedFindings: 0, missed: 0, knownMisses: 0, knownFalsePositivesTotal: 0 }
  runCases(manifest, { known, consumed, held, totals, failures })
  for (const entry of known) {
    if (!consumed.has(entry.id)) {
      failures.push(`FAIL known entry "${entry.id}" no longer applies: its delta is gone or changed. Remove it -- ${entry.reason}`)
    }
  }
  const recall = validateTotals(manifest, totals, failures)

  if (failures.length > 0) {
    for (const failure of failures) console.error(failure)
    console.error(`\n${failures.length} recall failure(s).`)
    process.exit(1)
  }

  for (const line of held) console.log(`  held: ${line}`)
  console.log(
    `Recall corpus: ${totals.ran} case(s) across ${ALL_RULES.size} rule(s), ${totals.testsAnalyzed} test(s) ` +
      `analyzed, ${totals.expectedFindings - totals.missed}/${totals.expectedFindings} expected finding(s) ` +
      `matched, ${totals.knownMisses} known miss(es), ${totals.knownFalsePositivesTotal} known false ` +
      `positive(s), ${held.length} known delta(s) held.`,
  )
  console.log(
    `Recall ${(recall * 100).toFixed(1)}% (floor ${(manifest.minimumRecall * 100).toFixed(1)}%, ` +
      `destination ${(manifest.recallDestination * 100).toFixed(1)}%).`,
  )
}

main()
