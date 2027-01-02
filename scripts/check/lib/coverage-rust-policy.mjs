// ---------------------------------------------------------------------------------------------
// THE RATCHET. Line-coverage floors are whole percentages, rounded down from the measurement.
// To tighten: raise one number.
// ---------------------------------------------------------------------------------------------
export const RUST_TOTALS = [
  { kind: 'lines', floor: 96, read: totals => totals.lines?.percent },
  { kind: 'regions', floor: 96, read: totals => totals.regions?.percent },
  { kind: 'functions', floor: 95, read: totals => totals.functions?.percent },
]
export const RUST_MIN_TESTS = 1_828 // 80% of the measured 2,286-test baseline.
export const RUST_MIN_INSTRUMENTED_LINES = 35_950 // 80% of 44,938 instrumented baseline lines.

export const RUST_MODULES = {
  'src/analysis.rs': 84,
  // Flush and replacement failure controls restore the pre-upgrade floor (22/23 lines).
  'src/atomic_write.rs': 95,
  'src/pairs.rs': 100,
  'src/cli.rs': 98,
  'src/config.rs': 98,
  // Config-path confinement: measured at 94.40% (118/125 instrumented lines). Uncovered: the
  // no-existing-ancestor fallback of `soft_canonicalize`, the `.` and root-`..` arms of lexical
  // normalization, and the symlink-unavailable skip in the test helper.
  'src/confine.rs': 94,
  // Confinement boundary controls are instrumented as a separate test-support module.
  'src/confine/contracts.rs': 100,
  // Extracted CLI rendering: measured at 98.72% (308/312 instrumented lines).
  'src/diagnostics.rs': 98,
  'src/exclusions.rs': 100,
  'src/discovery.rs': 94,
  // Bounded ignore loading: first measured at 96.61% (314/325 instrumented lines).
  'src/discovery/ignores.rs': 96,
  // JavaScript string text: measured at 91.94% (57/62); the 5 uncovered lines are the `panic!`
  // arms of this file's own test helpers, reached only by a malformed test input.
  // Lowered 2026-11-04 to 90.70% (39/43): the template-text reader and its test went with the
  // earlier analyzer; the 4 uncovered lines are this file's test-helper `panic!` arms.
  'src/lang/js_text.rs': 90,
  // Lossless UTF-16 boundaries: first measured at 99.20% (124/125 instrumented lines).
  'src/lang/text.rs': 99,
  'src/lang/manifest_fs.rs': 99,
  // Installable-package classification: first measured at 100% (51/51).
  'src/lang/packages.rs': 100,
  // Public CLI controls restore the pre-upgrade floor: 129/133 lines, unchanged 0.2pp tolerance.
  'src/main.rs': 97,
  // CLI stage owners: initial full-suite line measurements (covered/instrumented).
  'src/baseline_update.rs': 96, // 25/26.
  'src/file_settings.rs': 100, // 33/33.
  'src/globals_diagnostic.rs': 85, // 17/20.
  'src/live_read.rs': 94, // 186/197.
  'src/pipeline.rs': 98, // 218/221.
  'src/pipeline/output.rs': 100, // 48/48.
  'src/report_output.rs': 98, // 57/58.
  'src/revision_baseline.rs': 97, // 142/145.
  // Extraction-pass bookkeeping: measured at 95.96% (119/124 instrumented lines).
  'src/read_pass.rs': 95,
  // Native memory readers: measured 41/44 instrumented lines (93.18%) on macOS.
  'src/rss.rs': 93,
  'src/stdout.rs': 100,
  // New in this PR (commit a84a42d) and initially landed with no floor at all, which is what
  // caught it: the module added functions the tests did not reach, and `rust total functions`
  // dropped to 95.10%, below the 95.4% floor. Raised by testing what each `HeapBytes` impl
  // *computes* -- every `Modifier`/`EachRows`/`MockFactory`/`FixtureValue` variant's arm, the
  // `Arc<str>` apportionment through `MockedModule`, and `FieldBytes`/`ContextFieldBytes` summing
  // exactly to their totals -- rather than asserting any of them merely returns. Functions are
  // 100% (49/49) after that pass. Two of those functions are exercised only directly, not from
  // any production call site, and are tested anyway rather than left unmeasured:
  // `Context::heap_bytes` (production reaches `ContextFieldBytes::of` directly, bypassing the
  // trait method -- the direct test pins the two paths agreeing) and the `usize` arm of
  // `inline_only!` (no field in today's IR is a bare `usize`; every collection reports capacity
  // through arithmetic that never calls `.heap_bytes()` on the count itself).
  'src/memory.rs': 98,
  // Lowered 2026-11-04 to 96.98%: the earlier analyzer's IR (`Context` serialization, hook guards,
  // `TestCase` helpers) lost its only producer and is uncovered until it is deleted.
  'src/model.rs': 96,
  // Extracted incomplete-cause detection and ordered reason rendering: first measured at 100%
  // (131/131 instrumented lines).
  'src/model/incomplete.rs': 100,
  'src/package_json.rs': 94,
  'src/prerequisites.rs': 99,
  'src/modes.rs': 97,
  'src/modes/listing.rs': 94.6,
  // Initial Git catalog measurement: 89.67% (269/300 lines); defensive plumbing failures count.
  'src/modes/revision.rs': 89,
  // `src/reporters.rs` is the module root: the `Reporter` trait, the dispatch table, and the shared
  // test-support constructors. It was in the coverage report with no floor here, which this gate
  // refuses by design -- an unlisted module is retention nobody budgeted, the same argument
  // `check-memory.mjs` makes about an unlisted context field. Recorded at its measured 100.0%, so it
  // cannot drift down unnoticed.
  'src/reporters.rs': 100,
  'src/reporters/html.rs': 99,
  'src/reporters/json.rs': 98,
  // Lowered 2026-11-04 to 98.51%: the legacy test-record path lost its only producer with the
  // earlier analyzer and is uncovered until it is deleted.
  'src/reporters/jsonl.rs': 98,
  'src/reporters/sarif.rs': 99,
  'src/reporters/shared.rs': 100,
  'src/reporters/terminal.rs': 96,
  // Whole instrumented modules include inline test diagnostics: configuration covers 1852/1899
  // lines. Earlier production-only percentages no longer describe this population.
  'src/framework/vitest/config.rs': 97,
  // Comparison-scope controls cover 3087/3152 lines (97.94%), restoring the pre-upgrade 98% floor
  // under the unchanged shared instrumentation allowance. No measured paths are excluded.
  'src/framework/vitest/projects.rs': 98,
  // Version detection still covers 254/255 lines; its pre-upgrade 100% floor remains a follow-up.
  'src/framework/vitest/version.rs': 99.6,
  // The framework seam and the Vitest adapter's dialect: every runtime line is exercised by the
  // dialect's own tests and by the extractor reading it.
  'src/framework.rs': 100,
  'src/framework/presence.rs': 100,
  'src/framework/vitest.rs': 100,
  'src/framework/lifecycle.rs': 100, // Intrinsic meanings: 6/6 lines.
  'src/framework/vitest/titles.rs': 87,
  // Parsed placeholder and ordinary-body controls restore the pre-upgrade floor (75/80 lines).
  'src/framework/vitest/stub.rs': 92,
  // The next core, measured when it landed. What stays uncovered is mostly a `None` arm for a
  // node shape the ESTree serialization never produces (a specifier without `local`, a member
  // without `property`).
  // Rust 1.100 and Oxc 0.159 baseline: 98.00% (previous floor 100%).
  'src/lang.rs': 98,
  'src/lang/build.rs': 97,
  'src/lang/limits.rs': 96,
  'src/lang/resolve.rs': 96,
  // Nuxt generated-config discovery: first measured at 90.54% (134/148 lines).
  'src/lang/nuxt.rs': 90,
  // Committed filesystem adapter: every instrumented line must remain covered.
  'src/lang/sources.rs': 100,
  'src/lang/sources/resolution.rs': 100,
  'src/lang/scopes.rs': 96,
  'src/lang/syntax.rs': 93,
  'src/lang/tree.rs': 97,
  'src/inventory.rs': 96,
  'src/inventory/exports.rs': 97,
  'src/inventory/loads.rs': 98,
  'src/inventory/reading.rs': 98,
  'src/inventory/setup.rs': 100,
  // Retained import syntax and refusal replay: 154/157 instrumented lines (98.09%).
  'src/inventory/imports.rs': 98,
  // Bounded import traversal: focused measurement covers 123/130 lines (94.62%).
  'src/inventory/imports/traversal.rs': 94,
  'src/inventory/module.rs': 95,
  // Intrinsic mock facts: initial full-suite measurements, existing floors unchanged.
  'src/inventory/module/lifecycle.rs': 98, // 103/105 lines.
  'src/inventory/module/lifecycle/factory.rs': 96, // 49/51 lines.
  'src/inventory/module/lifecycle/instances.rs': 92, // 140/151 lines.
  // Carry the module's existing floor to each of its extracted proof owners.
  'src/inventory/module/analysis.rs': 95,
  'src/inventory/module/api_values.rs': 95,
  'src/inventory/module/bindings.rs': 95,
  'src/inventory/module/callability.rs': 95,
  'src/inventory/module/callee.rs': 95,
  'src/inventory/module/closed_wrappers.rs': 95,
  'src/inventory/module/collection.rs': 95,
  'src/inventory/module/exporting.rs': 95,
  'src/inventory/module/fixture.rs': 95,
  'src/inventory/module/import_origins.rs': 95,
  'src/inventory/module/links.rs': 95,
  'src/inventory/module/mock_receivers.rs': 95,
  'src/inventory/module/mocking.rs': 95,
  'src/inventory/module/reachability.rs': 95,
  'src/inventory/module/receivers.rs': 95,
  'src/inventory/module/reexports.rs': 95,
  'src/inventory/module/registrations.rs': 95,
  'src/inventory/module/runtime_links.rs': 95,
  'src/inventory/module/selection.rs': 95,
  'src/inventory/module/sites.rs': 95,
  'src/inventory/module/stored_builders.rs': 95,
  // Indexed span containment is guarded by exhaustive queries and an owned-chain work bound.
  'src/inventory/reach.rs': 99,
  // Runner invocation proofs: first measured at 89.52% (487/544 lines).
  'src/inventory/runners.rs': 89.5,
  // Initial measurements after separating runner reads and proofs.
  'src/inventory/runners/body.rs': 95, // 140/146 lines.
  'src/inventory/runners/exports.rs': 97, // 175/180 lines.
  'src/inventory/runners/parameters.rs': 96, // 170/176 lines.
  'src/inventory/runners/reader.rs': 90, // 207/228 lines.
  // Returned-object construction: first measured 199/211 lines (94.31%).
  'src/inventory/runners/returned.rs': 94,
  'src/normal.rs': 96,
  'src/normal/form.rs': 90,
  'src/normal/identity.rs': 90,
  'src/normal/identity/declarations.rs': 98, // 164/167 lines.
  'src/normal/identity/exports.rs': 100, // 108/108 lines.
  'src/normal/rows.rs': 90,
  'src/normal/row_identity.rs': 95,
  // Loop and iteration-callback populations: first measured 241/249 lines (96.79%).
  'src/normal/population.rs': 95,
  // Primitive and readonly literal-input proofs: first measured 604/667 lines (90.55%).
  'src/normal/row_values.rs': 90.5,
  'src/normal/titles.rs': 93,
  // Active suite admission: measured at 98.08% (51/52 lines).
  'src/normal/suites.rs': 98,
  // Hook effect proof: measured at 99.23% (129/130 lines).
  'src/normal/hooks.rs': 99.2,
  'src/normal/hooks/lifecycle.rs': 96, // 219/228 lines.
  'src/normal/hooks/ownership.rs': 96, // 29/30 lines.
  // Statement completions: the wrapper, measured at 100% (33/33 lines).
  'src/normal/completion.rs': 100,
  // Real parsed completion controls restore the pre-upgrade floor (360/368 lines).
  'src/lang/completion.rs': 96.7,
  'src/lang/proof.rs': 100,
  'src/lang/ownership.rs': 100,
  // Shared operand construction/completion: first measured 191/199 lines (95.98%).
  'src/lang/operands.rs': 95,
  'src/lang/calls.rs': 100,
  'src/corpus.rs': 99,
  // Initial measurements for the separated corpus read responsibilities.
  'src/corpus/case_admission.rs': 100, // 156/156 lines.
  'src/corpus/case_limit.rs': 100, // 68/68 lines.
  'src/corpus/case_names.rs': 100, // 92/92 lines.
  'src/corpus/case_options.rs': 97, // 78/80 lines.
  'src/corpus/case_reader.rs': 100, // 179/179 lines.
  'src/corpus/case_reader/frame.rs': 99, // 158/159 lines.
  'src/corpus/case_reader/frame/observe.rs': 98, // 166/168 lines.
  'src/corpus/case_rows.rs': 100, // 114/114 lines.
  'src/corpus/case_rows/reporting.rs': 99, // 205/206 lines.
  'src/corpus/context.rs': 99, // 139/140 lines.
  'src/corpus/engine.rs': 100, // 78/78 lines.
  'src/corpus/exclusion.rs': 97, // 89/91 lines.
  'src/corpus/file_facts.rs': 100, // 104/104 lines.
  'src/corpus/file_facts/ownership.rs': 94, // 56/59 lines.
  'src/corpus/file_read.rs': 100, // 179/179 lines.
  'src/corpus/frame_admission.rs': 100, // 173/173 lines.
  'src/corpus/imported.rs': 98, // 113/115 lines.
  'src/corpus/read_report.rs': 100, // 238/238 lines.
  'src/corpus/read_report/hooks.rs': 100, // 71/71 lines.
  'src/corpus/recording.rs': 98, // 218/221 lines.
  // Bounded suite invocations: first measured 160/173 lines (92.49%).
  'src/corpus/table_frames.rs': 92.4,
  // Owned primitive representations: all 29 instrumented lines exercised.
  'src/lang/scalar.rs': 100,
  // Retained next-engine ownership: first measured at 100% (165/165 lines).
  'src/corpus/memory.rs': 100,
  // Initial owned-record measurements; existing module floors are unchanged.
  'src/corpus/records.rs': 98.5,
  'src/reporters/jsonl/owned.rs': 89.7,
  // Whole-suite collection: measured at 93.60% (117/125 lines).
  'src/corpus/suites.rs': 93,
  // Hook-chain collection: measured at 99.47% (189/190 lines).
  'src/corpus/hooks.rs': 99.4,
  'src/corpus/hooks/declarations.rs': 99, // 170/171 lines.
  'src/corpus/hooks/scopes.rs': 100, // 122/122 lines.
  // First-party runner expansion: first measured at 94.18% (372/395 lines).
  'src/corpus/runners.rs': 94.1,
  // Initial measurements for the extracted runner proof and execution phases.
  'src/corpus/runners/batch.rs': 98, // 263/267 lines.
  'src/corpus/runners/batch/closure.rs': 97, // 170/175 lines.
  'src/corpus/runners/batch/hooks.rs': 100,
  'src/corpus/runners/batch/hooks/placement.rs': 98, // 144/146 lines.
  'src/corpus/runners/mock_state.rs': 97, // 39/40 lines.
  'src/corpus/runners/execution.rs': 98, // 157/160 lines.
  'src/corpus/runners/execution/lifecycle.rs': 98, // 86/87 lines.
  'src/corpus/runners/execution/reading.rs': 100, // 47/47 lines.
  'src/corpus/runners/factory_result.rs': 94, // 132/139 lines.
  'src/corpus/runners/facts.rs': 96, // 56/58 lines.
  'src/corpus/runners/frame_binding.rs': 99, // 163/164 lines.
  'src/corpus/runners/positions.rs': 99, // 110/111 lines.
  'src/corpus/runners/returned.rs': 98, // 193/195 lines.
  'src/corpus/runners/returned/bindings.rs': 97, // 83/85 lines.
  'src/corpus/runners/returned/link.rs': 96, // 89/92 lines.
  'src/corpus/runners/transforms.rs': 96, // 168/174 lines.
  'src/corpus/runners/transforms/syntax.rs': 87, // 162/186 lines.
  'src/corpus/runners/work.rs': 96, // 124/129 lines.
  'src/rules.rs': 100,
  'src/rules/names.rs': 100,
  'src/rules/rows.rs': 100,
  'src/rules/parameters.rs': 100,
  'src/rules/near.rs': 100,
  // Directional event inclusion: measured at 100% (56/56 lines).
  'src/rules/subsumed.rs': 100,
  // Suite reporting and child suppression: measured at 99.00% (99/100 lines).
  'src/rules/suites.rs': 99,
  'src/rules/suites/scopes.rs': 99.1,
  // Hook pair reporting: measured at 98.84% (85/86 lines).
  'src/rules/hooks.rs': 98.8,
  // The behavior trace: raised from its first floor (84.78%) after a pass driven by llvm-cov's
  // own uncovered-line list — statement and expression families, splice and recognizer
  // rejections, callee and destructuring paths. The 57 remaining uncovered lines are depth
  // bounds and grammar-guaranteed children.
  // Rust 1.100 and Oxc 0.159 baseline: 92.19% (previous floor 95%).
  'src/behavior.rs': 92.1,
  // Trace-only dataflow normalizations: raised from its first floor (89.70%) in the same pass —
  // pattern forms, effect families and the pruning guards.
  'src/behavior/dataflow.rs': 94,
  // Whole-pattern accounting and substitution eligibility: measured at 100% (30/30 lines).
  'src/behavior/bindings.rs': 100,
  // Test-only fixture harness: measured at 100.00% (35/35 lines).
  'src/testing.rs': 100,
}
