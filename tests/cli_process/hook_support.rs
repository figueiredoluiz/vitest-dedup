//! hook support for the process-level CLI contracts.
use super::*;

// =========================================================================================
// `--emit-test-fingerprints`'s `"hook"` records.
//
// `redundant-hook` compares hook bodies for alpha-equality but, before this record kind
// existed, published nothing that let a negative fixture prove its hooks were withheld for
// the claimed reason (`fixtures/duplicates/not-redundant-hook-different-body.test.ts`'s
// `unchecked` opt-out). These pin the same two claims that opt-out named as exactly statable:
// a literal-only difference must still show up at `alpha` while collapsing at `structural`,
// and two different hook kinds with byte-identical bodies must stay distinguishable.
// =========================================================================================

/// Sort borrowed JSONL records by their numeric line field.
pub(super) fn sorted_by_line(records: Vec<&serde_json::Value>) -> Vec<&serde_json::Value> {
    let mut records = records;
    records.sort_by_key(|record| record["line"].as_u64().unwrap());
    records
}

/// A `beforeEach` repeated one suite down, differing only in the string literal passed to
/// `connect`. Mirrors `not-redundant-hook-different-body.test.ts`.
pub(super) const TWO_BEFORE_EACH_HOOKS_DIFFERING_IN_A_LITERAL: &str = r#"
        import { describe, test, beforeEach, expect } from 'vitest';

        describe('reporting', () => {
            beforeEach(() => {
                connect('primary');
            });

            test('outer', () => {
                expect(1).toBe(1);
            });

            describe('regional', () => {
                beforeEach(() => {
                    connect('replica');
                });

                test('inner', () => {
                    expect(2).toBe(2);
                });
            });
        });
    "#;

/// A nested `beforeEach` whose body is byte-identical to the one above it, which is exactly
/// what `redundant-hook` fires on -- so one run produces both surfaces that publish a hook
/// `Location`: the `"hook"` fingerprint records and a `redundant-hook` finding.
/// The hook body overwrites a module binding with a constant, which the analyzer proves
/// idempotent; an ordinary call such as `connect('primary')` is unreportable, and a framework
/// reset is refused, so either would leave the assertions below no finding.
pub(super) const TWO_REDUNDANT_BEFORE_EACH_HOOKS: &str = r#"
        import { describe, test, beforeEach, expect } from 'vitest';

        let region = '';

        describe('reporting', () => {
            beforeEach(() => {
                region = 'primary';
            });

            test('outer', () => {
                expect(1).toBe(1);
            });

            describe('regional', () => {
                beforeEach(() => {
                    region = 'primary';
                });

                test('inner', () => {
                    expect(2).toBe(2);
                });
            });
        });
    "#;

/// Compare the finding's own location surface with the owned hook and test records.
pub(super) fn assert_redundant_hook_locations(lines: &[serde_json::Value]) {
    // Sibling surface, same `Location`: the finding `emit_redundant_hook` builds directly
    // from `hook.location`.
    let redundant = records_of(lines, "finding")
        .into_iter()
        .filter(|record| record["rule"] == "redundant-hook")
        .collect::<Vec<_>>();
    assert_eq!(
        redundant.len(),
        1,
        "the nested beforeEach repeats the outer one verbatim, so exactly one \
             `redundant-hook` finding must fire -- without it this test would assert nothing \
             about the finding surface: {lines:#?}"
    );
    let locations = redundant[0]["locations"]
        .as_array()
        .expect("a finding carries an array of locations");
    assert_eq!(locations.len(), 2, "{}", redundant[0]);
    for location in locations {
        assert_eq!(
            location["path"], "suites/hooks.test.ts",
            "a `redundant-hook` finding's locations come straight from `hook.location`, so \
                 they must be relativized too -- otherwise this one rule names an absolute path \
                 where every other rule names a relative one, and its baseline fingerprint \
                 (hashed from these paths) stops matching across checkouts: {}",
            redundant[0]
        );
    }
}
