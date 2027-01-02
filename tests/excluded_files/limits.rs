//! Refusal boundaries preserve a read control at the exact accepted neighbour.
use super::*;

/// The byte ceiling admits a valid source at the limit and refuses the next byte.
#[test]
fn source_byte_limit_retains_the_exact_accepted_neighbour() {
    let ceiling = vitest_dedup::discovery::MAX_SOURCE_FILE_BYTES as usize;
    for (bytes, refused) in [(ceiling, false), (ceiling + 1, true)] {
        let directory = tempfile::tempdir().unwrap();
        write(directory.path(), "clean.test.ts", CLEAN);
        let mut source = CLEAN.to_owned();
        source.extend(std::iter::repeat_n(' ', bytes - source.len()));
        write(directory.path(), "bounded.test.ts", source);
        let run = analyze(directory.path(), &[]);
        assert_eq!(run.json["testsAnalyzed"], if refused { 1 } else { 2 });
        if refused {
            assert_listed(
                &run,
                &[Expect {
                    path: "bounded.test.ts",
                    reason: "file-too-large",
                    others: &[],
                    excluded: 0,
                    total: 0,
                }],
            );
        } else {
            assert_eq!(run.json["incomplete"], false);
            assert_eq!(run.json["excludedFiles"], serde_json::json!([]));
        }
    }
}

/// The current parser's documented lexical nesting limit is inclusive.
#[test]
pub(super) fn source_nesting_refusal_retains_the_exact_accepted_neighbour() {
    for (depth, refused) in [(256, false), (257, true)] {
        let directory = tempfile::tempdir().unwrap();
        write(directory.path(), "clean.test.ts", CLEAN);
        let source = format!("const value = {}0{};\nimport {{ test, expect }} from 'vitest';\ntest('bounded', () => expect(2).toBe(2));\n",
            "[".repeat(depth), "]".repeat(depth));
        write(directory.path(), "bounded.test.ts", source);
        let run = analyze(directory.path(), &[]);
        assert_eq!(run.json["testsAnalyzed"], if refused { 1 } else { 2 });
        if refused {
            assert_listed(
                &run,
                &[Expect {
                    path: "bounded.test.ts",
                    reason: "source-limit",
                    others: &[],
                    excluded: 0,
                    total: 0,
                }],
            );
        } else {
            assert_eq!(run.json["incomplete"], false);
            assert_eq!(run.json["excludedFiles"], serde_json::json!([]));
        }
        assert!(run.json["findings"].as_array().unwrap().is_empty());
    }
}
