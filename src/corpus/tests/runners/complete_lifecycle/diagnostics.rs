//! Diagnostic hook collection preserves the independent binding allowance.

use super::*;
use crate::behavior::BindingWork;

const HELPER: &str = "import { beforeEach, test, expect } from 'vitest';
    let ready = 0;
    export function install() { beforeEach(() => { ready = 1; });
      test('expanded', () => { const [left, right] = [1, 1]; expect(left).toBe(right); }); }";

/// Both admitted scopes and an unproved suite retain the ordinary callback's binding work.
#[test]
fn binding_work_is_independent_of_imported_hook_diagnostics() {
    for (invoke, diagnostics, admitted) in [
        ("install();", false, true),
        ("install();", true, true),
        ("describe('scope', () => { install(); });", true, true),
        (
            "describe('scope', (context) => { install(); });",
            true,
            false,
        ),
    ] {
        let source = format!("import {{ test, describe, expect }} from 'vitest'; import {{ install }} from './helper';
            {invoke} test('later', () => {{ const [left, right] = [1, 1]; expect(left).toBe(right); }});");
        let run = Run {
            diagnostics,
            binding_work: BindingWork::with_limit(if admitted { 6 } else { 3 }),
            diagnostic_binding_work: BindingWork::with_limit(2),
            ..Default::default()
        };
        let (run, corpus) = snapshot(&source, ("helper.ts", HELPER), run);
        assert_eq!(corpus.tests.len(), 2, "{invoke}, {diagnostics}");
        assert_eq!(
            corpus.diagnostic_hooks.len(),
            usize::from(admitted && diagnostics)
        );
        if admitted && diagnostics {
            let [(_, hook)] = corpus.diagnostic_hooks.as_slice() else {
                panic!("one hook expected")
            };
            assert!(hook
                .views
                .as_ref()
                .is_some_and(|views| views.trace.is_some()));
        }
        retained_work(&run, &corpus, admitted);
    }
}

/// A diagnostic-only read spends neither the test's nor its caller's independent allowance.
fn retained_work(run: &Run, corpus: &FileCorpus, admitted: bool) {
    assert_eq!(run.diagnostic_binding_work, BindingWork::with_limit(2));
    let complete: Vec<_> = corpus
        .tests
        .iter()
        .filter(|test| test.exclusion.is_none() && test.trace_complete)
        .collect();
    assert_eq!(complete.len(), if admitted { 2 } else { 1 });
    assert!(complete
        .iter()
        .any(|test| test.title.as_deref() == Some("later")));
}
