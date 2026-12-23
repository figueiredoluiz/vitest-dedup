use super::*;

/// Non-hoisted mocks alter dynamic imports when they run, so their file needs a context refusal.
#[test]
fn non_hoisted_mocks_are_found_only_through_stable_vitest_bindings() {
    let refused = [
        "import { vi } from 'vitest'; vi.doMock('./dep', () => ({}));",
        "import { vi as mocker } from 'vitest'; mocker.doUnmock('./dep');",
        "import { vi } from 'vitest'; vi['doMock']('./dep', () => ({}));",
        "import { vi } from 'vitest'; const mocker = vi; mocker.doMock('./dep');",
        "import * as vitest from 'vitest'; vitest.vi.doMock('./dep');",
        "import * as vitest from 'vitest'; vitest['vi'].doMock('./dep');",
        // A mock Vitest does not hoist, outside a top-level statement.
        "import { test } from 'vitest'; import { vi as tools } from 'vitest'; test('a', () => { tools.mock('./dep') });",
        "import { test, vi } from 'vitest'; test('a', () => { vi['mock']('./dep') });",
        "import { vi as tools } from 'vitest'; const mocked = tools.mock('./dep');",
        // A hoisted call outside the top level: Vitest refuses the file, reachable or not.
        "import { test, vi } from 'vitest'; test('a', () => { vi.mock('./dep') });",
        "import { describe, vi } from 'vitest'; describe('s', () => { vi.unmock('./dep') });",
        "import { vi } from 'vitest'; if (globalThis.flag) vi.mock('./dep');",
        "import { vi } from 'vitest'; function never() { return; vi.mock('./dep') }",
        "import { vi } from 'vitest'; const mocked = vi.mock('./dep');",
        "import { vi } from 'vitest'; if (import.meta.vitest) vi.mock('./dep');",
        "import { vi } from 'vitest'; if (globalThis.vitest) { vi.mock('./dep') }",
        // A guard does not lift a call out of another call Vitest hoists.
        "import { vi } from 'vitest'; vi.mock('./dep', () => { if (import.meta.vitest) { vi.mock('./x') } return {} });",
        "import { vi } from 'vitest'; vi.unmock((() => { if (import.meta.vitest) { vi.mock('./x') } return './dep' })());",
        "import { vi } from 'vitest'; vi.hoisted(() => { if (import.meta.vitest) { vi.mock('./x') } });",
        "import { vi } from 'vitest'; vi.mock('./dep', () => vi.hoisted(() => ({})));",
        // In place, an `import()` target is not rewritten to its path, and the call throws.
        "import { vi as tools } from 'vitest'; tools.mock(import('./dep'));",
        "import { vitest as tools } from 'vitest'; tools.unmock(await import('./dep'));",
        // Optional: where Vitest runs it depends on what else in the file it hoists.
        "import { vi } from 'vitest'; vi?.mock('./dep');",
        "import { vi } from 'vitest'; vi.mock?.('./dep');",
    ];
    for source in refused {
        let found = inventory_of(source, &[], false).0;
        assert!(found.non_hoisted_mock, "{source}");
        assert!(found.in_place_mocks.is_empty(), "{source}");
    }
}

#[test]
fn hoisted_and_non_framework_mocks_leave_no_in_place_record() {
    for source in [
        "import { vi } from 'vitest'; vi.mock('./dep', () => ({}));",
        "import { vi } from 'vitest'; vi.unmock('./dep');",
        "import { vi } from 'vitest'; vi.mock(import('./dep'), () => ({}));",
        "import { vi } from 'vitest'; vi.mock(await import('./dep'));",
        "import { doMock } from 'other'; doMock('./dep');",
        "const vi = { doMock() {} }; vi.doMock('./dep');",
        "import { vi } from 'vitest'; const { helper = { doMock() {} } } = vi; helper.doMock('./dep');",
        "import { vitest as vi } from 'vitest'; vi.mock('./dep');",
        "import { test, vi } from 'vitest'; (vi).mock('./dep');",
        // Vitest hoists from the top level of an in-source guard's block as from the module's.
        "import { vi } from 'vitest'; if (import.meta.vitest) { vi.mock('./dep'); vi.unmock('./x') }",
        "import { vi } from 'vitest'; function f() { if (import.meta.vitest) { vi.mock('./dep') } }",
        "import { vi } from 'vitest'; if ((import.meta.vitest)) { vi.mock('./dep') }",
        "import { vi } from 'vitest'; vi.fn(() => { if (import.meta.vitest) { vi.mock('./dep') } });",
        "import { vi } from 'vitest'; if (import.meta /* c */ .vitest) { vi.mock('./dep') }",
        "import { vi } from 'vitest'; const value = vi.hoisted(() => 1); vi.mock('./dep');",
        "import { vi as tools } from 'other'; tools.mock('./dep');",
    ] {
        let found = inventory_of(source, &[], false).0;
        assert!(!found.non_hoisted_mock, "{source}");
        assert!(found.in_place_mocks.is_empty(), "{source}");
    }
}

#[test]
fn mock_calls_are_recorded_at_their_execution_site() {
    // A top-level call through any other spelling is recorded where it runs.
    let recorded = |source: &str| {
        let found = inventory_of(source, &[], false).0;
        assert!(!found.non_hoisted_mock, "{source}");
        found
            .in_place_mocks
            .iter()
            .map(|mock| mock.callee.clone())
            .collect::<Vec<_>>()
    };
    for source in [
        "import { vi as tools } from 'vitest'; tools.mock('./dep');",
        "import { vi } from 'vitest'; vi['mock']('./dep');",
        "import * as framework from 'vitest'; framework.vitest.mock('./dep');",
    ] {
        assert_eq!(recorded(source), ["vi.mock"], "{source}");
    }
    assert_eq!(
        recorded("import { vitest as tools } from 'vitest'; tools.unmock('./dep');"),
        ["vi.unmock"]
    );
    let rewritten_global = "globalThis.vi = { doMock() {} }; vi.doMock('./dep', () => ({}));";
    assert!(
        !inventory_of(rewritten_global, &[], true).0.non_hoisted_mock,
        "{rewritten_global}"
    );
}

/// Repeated receivers share a symbol classification in every mock inventory pass.
#[test]
fn mock_aliases_classify_each_binding_once_per_module() {
    for (origin, expected_calls) in [("vitest", 5), ("./ordinary", 0)] {
        let source = format!(
            "import {{vi as tools}} from '{origin}'; import * as framework from '{origin}';
             const first = tools, second = first;
             second.mock('./a'); first.unmock('./a'); second.mock('./b', () => ({{}}));
             framework.vi.mock('./c'); framework.vitest.unmock('./c'); framework.mock('./d');
             const copy = framework; copy.vi.mock('./e');"
        );
        super::super::module::take_mock_bindings();
        let (found, parsed) = inventory_with_tree(&source, &[], false);
        let work = super::super::module::take_mock_bindings();
        assert_eq!(parsed.parse_errors, 0);
        assert!(!found.non_hoisted_mock);
        assert!(!found.unreadable_mock_factory);
        assert_eq!(found.in_place_mocks.len(), expected_calls);
        if expected_calls != 0 {
            let calls: Vec<_> = found
                .in_place_mocks
                .iter()
                .map(|m| m.callee.as_str())
                .collect();
            assert_eq!(
                calls,
                ["vi.mock", "vi.unmock", "vi.mock", "vi.mock", "vi.unmock"]
            );
        }
        assert_eq!(work, 4, "{origin}");
    }
}
