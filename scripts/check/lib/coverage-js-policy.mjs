// Re-pinned 2026-09-19, after `check-mutation-score.mjs` and then the memory gates' five modules
// joined the table. It went DOWN, from 89.4 to 86.7, because two of the five are gate entry
// points whose measurement paths need a release binary -- a lower total over more measured files
// is the honest direction here, and the alternative was leaving them in JS_NOT_MEASURED where
// their real coverage would not have counted at all. The note this replaces deferred the move until the concurrent change landed;
// it has, so the floor is measured rather than deferred again. Every module in the table also
// carries its own floor, so the total is a backstop and not the only thing guarding anything.
//
// Re-pinned 2026-09-20 to 88.2, up from 86.7, when `check-doc-accuracy.mjs` joined the table at
// 95.9%. A module that arrives ABOVE the total has to move the total with it, or the backstop
// silently acquires slack -- the whole set could then regress by the difference and still pass.
// Re-pinned 2026-09-27 to 83.2, DOWN from 88.2 -- the one direction this ratchet is not supposed
// to move, so the reason is recorded here rather than only in a commit message. Nothing became
// less tested. `lib/fixture-directives.test.mjs` landed and measured two files that had been
// exempt in JS_NOT_MEASURED: `lib/fixture-directives.mjs` (97.4%, fine) and `lib/isolation.mjs`
// (48.6%, not fine). Adding a large poorly-covered file to the denominator moved the average.
// The exemption was hiding it; the floor now shows it. `lib/isolation.mjs` is the debt this step
// creates and it is the next thing to raise -- when it does rise, this total must be re-pinned
// upward in the same commit.
export const JS_TOTAL = 83
export const JS_MIN_TESTS = 100 // 235 today across the 15 enumerated suite files.

export const JS_MODULES = {
  'scripts/check/check-coverage.mjs': 73,
  'scripts/check/lib/coverage-rust-policy.mjs': 100,
  'scripts/check/lib/coverage-js-policy.mjs': 100,
  'scripts/dev/verify.mjs': 100,
  'scripts/dev/windows-context.mjs': 100,
  // The rest is the entry point.
  'scripts/dev/cargo-tests.mjs': 96,
  // The rest of each is the entry point and the subprocess calls a real run makes.
  'scripts/dev/probe.mjs': 77,
  'scripts/dev/revert-proof.mjs': 97,
  'scripts/dev/proof-command.mjs': 95,
  'scripts/dev/route-variants.mjs': 95,
  'scripts/check/lib/coverage-platform.mjs': 100,
  'scripts/check/lib/coverage-floor.mjs': 100,
  'scripts/check/lib/coverage-format.mjs': 100,
  'scripts/check/lib/coverage-rust-grade.mjs': 100,
  'scripts/check/lib/coverage-js-run.mjs': 100,
  'scripts/check/lib/coverage-js-lcov.mjs': 100,
  'scripts/check/lib/coverage-js-report.mjs': 100,
  'scripts/check/lib/coverage-js-summary.mjs': 100,
  'scripts/check/lib/coverage-rust-report.mjs': 100,
  'scripts/check/lib/coverage-rust-run.mjs': 100,
  'scripts/check/lib/coverage-rust-process.mjs': 100,
  'scripts/check/lib/oracle-vitest-cache.mjs': 100,
  // Action pin gate measured 67/67 lines with owned YAML cases.
  'scripts/check/check-action-pins.mjs': 100,
  'scripts/check/check-docstrings.mjs': 100,
  // Both were in JS_NOT_MEASURED as "reached only through a gate that needs a release binary".
  // `lib/fixture-directives.test.mjs` (2026-09-27) made that false for the parser, and pulled
  // `lib/isolation.mjs` in with it. Floors are set at the measured value, as ratchets. The
  // parser is the gate for every fixture in the corpus, so its floor is deliberately high;
  // isolation.mjs is the dimension-checking half of a gate whose other half still needs the
  // binary, which is why it sits under 50%.
  'scripts/check/lib/fixture-directives.mjs': 97,
  'scripts/check/lib/isolation.mjs': 48,
  '.github/actions/vitest-dedup/index.js': 85,
  'npm/lib/launcher.mjs': 98,
  'npm/bin/vitest-dedup.js': 100,
  'npm/lib/targets.mjs': 100,
  // The two memory gates are entry points that need a release binary, so most of each file is a
  // measurement path no unit test can reach. What IS covered is the part that runs before the
  // binary is resolved -- argument handling -- which `lib/memory-record.test.mjs` spawns both
  // scripts to exercise, because an unknown flag silently ignored is its own defect. They are in
  // this table rather than in JS_NOT_MEASURED because the coverage is real; the floors are low
  // and honest rather than absent and invisible.
  'scripts/check/check-memory-scaling.mjs': 54,
  'scripts/check/check-memory.mjs': 65,
  // The documentation-accuracy gate. Unlike the two memory gates above it is a pure reader --
  // no binary, no corpus, no spawn -- so its own suite reaches nearly all of it, and the
  // floor is correspondingly high rather than honestly low.
  'scripts/check/check-doc-accuracy.mjs': 95,
  'scripts/check/check-mutation-score.mjs': 98,
  // Both modules arrived in the public-repository tree with dedicated suites but no coverage
  // policy entry. The secret scanner's suite was also omitted from this enumerated run. Register
  // the measured floors rather than leaving every unrelated change behind a red completeness gate.
  'scripts/check/check-secret-scan.mjs': 82,
  // The collection oracle. Its suite covers the comparison, both record views and the config it
  // writes; the uncovered lines are the two spawns (Vitest and the analyzer), which the gate runs.
  'scripts/check/lib/collection-oracle.mjs': 85,
  'scripts/check/lib/collection-oracle-stubs.mjs': 100,
  'scripts/check/lib/hooks-differential.mjs': 100,
  'scripts/check/lib/title-cases.mjs': 100,
  'scripts/check/lib/oracle-cases.mjs': 100,
  'scripts/check/lib/next-duplicates.mjs': 100,
  'scripts/check/lib/external-corpus-retention.mjs': 98,
  // The attribution-leak gate. A pure reader like the two above, and the floor is 100 because this
  // one has a trap worth recording: its name sweep only runs where the untracked benchmark manifest
  // is on disk, so the first floor here was measured at 88.6% on a machine that HAD the manifest and
  // CI -- which does not -- reached 84.2% and failed. The number was real and its scope was not
  // checked. The fix was not a lower floor but a test that builds a manifest in a temporary root, so
  // both branches are driven wherever the suite runs and the two environments agree.
  // The runtime oracle. Its suite drives every judgment through an injected run; what stays
  // uncovered is the real spawn and its report read, exercised by the gate itself in
  // `npm run check` — the same shape the collection oracle's floor absorbs.
  'scripts/check/check-behavior-runtime.mjs': 76,
  'scripts/check/check-name-leak.mjs': 100,
  // The entry point every pure-reader gate shares. Its whole body is the three decisions a gate
  // would otherwise each make alone -- a throw is a failure, failures go to stderr, an imported
  // module does nothing -- so its own suite drives all of them with the streams injected.
  'scripts/check/lib/gate-main.mjs': 100,
  'scripts/check/lib/js-tokens.mjs': 87,
  'scripts/check/lib/memory-corpus.mjs': 97,
  'scripts/check/lib/memory-record.mjs': 94,
  'scripts/check/lib/recall-runner.mjs': 87,
  'scripts/check/lib/corpus-labels.mjs': 98,
  'scripts/check/lib/corpus-evaluation.mjs': 98,
  'scripts/check/lib/owned-records.mjs': 100,
  'scripts/check/lib/corpus-comparison.mjs': 98,
  'scripts/check/lib/excluded-share.mjs': 100,
  'scripts/check/evaluate-corpus.mjs': 98,
  'scripts/check/lib/output-equivalence.mjs': 98,
  'scripts/check/lib/equivalence-shim.mjs': 100,
  // The driver's `main` builds a baseline with Cargo and runs the Rust test executables, which no
  // unit test does; argument parsing and tag selection are the covered part.
  'scripts/check/check-output-equivalence.mjs': 46,
  'scripts/check/lib/manifest-schema.mjs': 100,
  // Reached only as a dependency of `memory-record.mjs`, which imports it for the exit-code
  // contract. Its own callers all spawn a release binary, so the covered lines are the parsing
  // and the contract check, not the spawn paths -- it was in JS_NOT_MEASURED until the memory
  // gates started importing it, and the gate caught the stale exemption rather than leaving a
  // hole that is no longer there.
  'scripts/check/lib/run-analyzer.mjs': 58,
  'scripts/check/lib/rust-test-modules.mjs': 97,
  // 79.3, not 81.7, and nothing became less tested: `planChangelog` was removed with the manual
  // changelog, and it was 77 COVERED lines. What remains uncovered is the same CLI entrypoint block
  // as before -- unreachable from an import-based test by construction -- so a fixed numerator over
  // a smaller denominator is a lower percentage. Two guards the deleted tests reached incidentally
  // (the exactly-one-site check, `cargoLockVersion` by name) now have direct tests, which is the
  // part of this drop that was real.
  'scripts/release/bump-version.mjs': 79,
  // The pure release identity guard is imported by recovery-release.test.mjs (15/30 lines).
  // The gh CLI adapter runs as a separate process in the workflow, outside this coverage run.
  'scripts/release/check-recovery-release.mjs': 50,
  // Measured at 85/87 lines (97.70%), including the portable CLI subprocess test
  // through Node's inherited coverage environment.
  'scripts/release/recover-npm-binaries.mjs': 97,
  'scripts/release/release-comparison.mjs': 98,
  'scripts/release/platform-package.mjs': 100,
  'scripts/release/prepare-npm-packages.mjs': 65,
  'scripts/release/publish-npm-packages.mjs': 97,
  // The pure tag/ref/commit guard is exercised by release-context.test.mjs. Its CLI environment
  // adapter runs in the workflow, outside the in-process coverage run (21/36 lines measured).
  'scripts/release/validate-release-context.mjs': 58,
  'scripts/release/verify-npm-binaries.mjs': 76,
  'scripts/release/version-sites.mjs': 97,
}

/**
 * Production JS that the suites below do not load, each with the reason. Named here rather than
 * left out, because "absent from the report" and "fine" print identically -- this is the list that
 * makes the hole countable; closing it is tracked in the open issues.
 *
 * A file that is neither here nor in `JS_MODULES` fails the gate.
 */
export const JS_NOT_MEASURED = {
  'scripts/check/check-agent-skills.mjs': 'gate entry point, run as a process by CI and never imported',
  'scripts/check/check-collection-oracle.mjs': 'gate entry point; needs a release binary and the pinned Vitest devDependency, and spawns both per directory',
  'scripts/check/lib/collection-probe-runner.mjs': 'loaded by Vitest as its test runner inside a Vitest worker, never imported by a node --test suite; the run excludes it from coverage because a spawned worker can leak it into the report, and the collection oracle gate checks it against a self-check directory',
  'scripts/check/lib/collect-benchmarks.mjs': 'run as a child process by `collectBenchmarks`, never imported; it loads the pinned `vitest4` package and needs a directory to collect, and the collection oracle gate checks its output against the analyzer on every case that declares Vitest 4, with a floor on benchmarks compared',
  'scripts/check/check-title-properties.mjs': 'gate entry point; needs a release binary and the pinned Vitest devDependency, and spawns both over the generated title cases; the generation, shrinking and verdict it runs live in lib/title-cases.mjs, which its suite covers',
  'scripts/check/check-hooks-differential.mjs': 'gate entry point; needs a release binary and the pinned Vitest devDependency, and spawns both over the generated cases',
  'scripts/check/check-duplicates-corpus.mjs': 'gate entry point; needs a release binary',
  'scripts/check/check-duplication.mjs': 'gate entry point; needs jscpd',
  'scripts/check/check-fixture-isolation.mjs': 'gate entry point; needs a release binary',
  'scripts/check/check-recall.mjs': 'gate entry point; needs a release binary, and its assertions are over that binary\'s output rather than over in-process state',
  'scripts/check/check-release-workflow.mjs': 'gate entry point, run as a process by CI',
  'scripts/check/run-action-tests.mjs': 'test-runner wrapper; running it under coverage would recurse',
  'scripts/check/run-external-corpus.mjs': 'needs ~1GB of clones and a local, untracked manifest of the third-party repositories to clone',
  'scripts/check/verify-titles.mjs': 'gate entry point; needs a release binary AND the pinned Vitest devDependency (it spawns both to diff rendered titles against the runtime), and its interesting logic is the spawn sequence rather than in-process state',
  'scripts/check/run-npm-tests.mjs': 'test-runner wrapper; running it under coverage would recurse',
  'scripts/release/check-npm-trusted-publishing.mjs': 'local npm-version preflight, outside the enumerated coverage suites',
  'scripts/release/check-release-version.mjs': 'gate entry point, run as a process by CI',
}
