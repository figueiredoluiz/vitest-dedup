use super::*;

/// A function held in a local wrapper's result is not proved inert.
#[test]
fn a_local_wrapper_result_holding_a_function_stays_opaque() {
    // Vitest 3.2.7, 4.1.12 and 5.1.0 register `a` through `made.run()`.
    let found = sites(
        "import { test } from 'vitest'\n\
         function make() { return { run: () => test('a', () => {}) } }\n\
         const made = make()\n\
         made.run()",
        &[],
        false,
    );
    assert!(
        found.iter().any(|site| site.starts_with("wrapper@4:")),
        "{found:?}"
    );
}

/// An exported alias of the mocking receiver or framework namespace escapes the local proof.
#[test]
fn exported_mocking_alias_escapes_receiver_proof() {
    let control = sites(
        "import { test } from 'vitest'\n\
         const run = (0, test.extend({}))\n\
         run('stored', () => {})",
        &[],
        false,
    );
    assert!(
        control.iter().any(|site| site.starts_with("wrapper@3:")),
        "{control:?}"
    );
    for escaped in [
        "import { test, vi } from 'vitest'\n\
         export const mocks = vi\n\
         const run = (0, test.extend({}))\n\
         run('stored', () => {})",
        "import { test, vi } from 'vitest'\n\
         const alias = vi\n\
         export const mocks = alias\n\
         const run = (0, test.extend({}))\n\
         run('stored', () => {})",
        "import * as vitest from 'vitest'\n\
         export const ns = vitest\n\
         const run = (0, vitest.test.extend({}))\n\
         run('stored', () => {})",
    ] {
        let found = sites(escaped, &[], false);
        assert!(
            found.is_empty(),
            "expected escaped receiver to withhold stored sequence builder proof:\n{escaped}\ngot {found:?}"
        );
    }
}
