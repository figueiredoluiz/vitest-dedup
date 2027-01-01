//! Configuration read boundaries for conditional namespace registration.
#[derive(Clone, Copy)]
pub(super) struct Inputs<'a> {
    pub helper: &'a str,
    pub helper2: &'a str,
    pub barrel: &'a str,
    pub undecodable: &'a [u8],
    pub at_limit: &'a [u8],
    pub past_limit: &'a [u8],
}

/// Analysis root, entry, statements, auxiliary files, expected loads and catalog readability.
pub(super) type ReadCase<'a> = (
    &'a str,
    &'a str,
    &'a str,
    Vec<(&'a str, &'a [u8])>,
    usize,
    bool,
);

/// Visit every original configuration case in its original order.
pub(super) fn cases(inputs: Inputs<'_>) -> impl Iterator<Item = ReadCase<'_>> {
    direct_and_mocked(inputs)
        .into_iter()
        .chain(selected_boundaries(inputs))
        .chain(unselected_and_workspace(inputs))
        .chain(ancestor_boundaries(inputs))
        .chain(discovery_boundaries(inputs))
}

/// The direct and mocked configuration cases.
fn direct_and_mocked(inputs: Inputs<'_>) -> [ReadCase<'_>; 2] {
    let helper = inputs.helper;
    let helper2 = inputs.helper2;
    let barrel = inputs.barrel;
    let undecodable = inputs.undecodable;
    [
        // Two helpers by direct imports: both loads are recorded, so nothing is withheld.
        (
            "",
            "conditional.test.ts",
            "import { expect, test } from 'vitest';\nimport './helper'\nimport './helper2'",
            vec![
                ("helper.ts", helper.as_bytes()),
                ("helper2.ts", helper2.as_bytes()),
                ("vitest.config.ts", undecodable),
            ],
            2,
            true,
        ),
        // A mock Vitest hoists above the imports: the file proves no dependency.
        (
            "",
            "conditional.test.ts",
            "import { expect, test, vi } from 'vitest';\nvi.mock('./barrel', () => ({}))\n\
             import './barrel'",
            vec![
                ("barrel.ts", barrel.as_bytes()),
                ("helper.ts", helper.as_bytes()),
                ("vitest.config.ts", undecodable),
            ],
            0,
            true,
        ),
    ]
}

/// The selected boundaries configuration cases.
fn selected_boundaries(inputs: Inputs<'_>) -> [ReadCase<'_>; 2] {
    let helper = inputs.helper;
    let barrel = inputs.barrel;
    let undecodable = inputs.undecodable;
    let at_limit = inputs.at_limit;
    [
        // One helper behind a namespace re-export: whether its load is recorded is the
        // configuration's answer, so it is read.
        (
            "",
            "conditional.test.ts",
            "import { expect, test } from 'vitest';\nimport './barrel'",
            vec![
                ("barrel.ts", barrel.as_bytes()),
                ("helper.ts", helper.as_bytes()),
                ("vitest.config.ts", undecodable),
            ],
            0,
            false,
        ),
        (
            "",
            "conditional.test.ts",
            "import { expect, test } from 'vitest';\nimport './barrel'",
            vec![
                ("barrel.ts", barrel.as_bytes()),
                ("helper.ts", helper.as_bytes()),
                ("vitest.config.ts", at_limit),
            ],
            1,
            true,
        ),
    ]
}

/// The unselected and workspace configuration cases.
fn unselected_and_workspace(inputs: Inputs<'_>) -> [ReadCase<'_>; 2] {
    let helper = inputs.helper;
    let barrel = inputs.barrel;
    let undecodable = inputs.undecodable;
    let past_limit = inputs.past_limit;
    [
        // A byte beyond the limit cannot cause a committed UTF-8 read failure.
        (
            "",
            "conditional.test.ts",
            "import { expect, test } from 'vitest';\nimport './barrel'",
            vec![
                ("barrel.ts", barrel.as_bytes()),
                ("helper.ts", helper.as_bytes()),
                ("vitest.config.ts", past_limit),
            ],
            0,
            true,
        ),
        // One helper behind a star the file declares: no import selects it, so nothing is
        // recorded whatever the configuration says.
        (
            "",
            "conditional.test.ts",
            "import { expect, test } from 'vitest';\nexport * from './helper'",
            vec![
                ("helper.ts", helper.as_bytes()),
                ("vitest.config.ts", undecodable),
            ],
            0,
            true,
        ),
    ]
}

/// The ancestor boundaries configuration cases.
fn ancestor_boundaries(inputs: Inputs<'_>) -> [ReadCase<'_>; 2] {
    let helper = inputs.helper;
    let barrel = inputs.barrel;
    let undecodable = inputs.undecodable;
    [
        // A workspace file withholds the proof by itself: the nearer configuration is not read
        // for a decision the root already made.
        (
            "",
            "tests/conditional.test.ts",
            "import { expect, test } from 'vitest';\nimport '../barrel'",
            vec![
                ("barrel.ts", barrel.as_bytes()),
                ("helper.ts", helper.as_bytes()),
                ("tests/vitest.config.ts", undecodable),
                ("vitest.workspace.ts", b"export default []\n"),
            ],
            0,
            true,
        ),
        // A non-regular ancestor configuration withholds the proof by itself: the nearer
        // configuration is not read for a decision the root already made.
        (
            "",
            "tests/conditional.test.ts",
            "import { expect, test } from 'vitest';\nimport '../barrel'",
            vec![
                ("barrel.ts", barrel.as_bytes()),
                ("helper.ts", helper.as_bytes()),
                ("tests/vitest.config.ts", undecodable),
                ("vitest.config.ts/marker.txt", b"not a file\n"),
            ],
            0,
            true,
        ),
    ]
}

/// The discovery boundaries configuration cases.
fn discovery_boundaries(inputs: Inputs<'_>) -> [ReadCase<'_>; 2] {
    let helper = inputs.helper;
    let barrel = inputs.barrel;
    let undecodable = inputs.undecodable;
    [
        // A configuration above the analysis root withholds the proof by itself: the nearer
        // configuration inside the root is not read.
        (
            "pkg",
            "pkg/tests/conditional.test.ts",
            "import { expect, test } from 'vitest';\nimport '../barrel'",
            vec![
                ("pkg/barrel.ts", barrel.as_bytes()),
                ("pkg/helper.ts", helper.as_bytes()),
                ("pkg/tests/vitest.config.ts", undecodable),
                ("vitest.config.ts", b"export default {}\n"),
            ],
            0,
            true,
        ),
        // A configuration Vitest passes over is not read: the governing one admits the load.
        (
            "",
            "conditional.test.ts",
            "import { expect, test } from 'vitest';\nimport './barrel'",
            vec![
                ("barrel.ts", barrel.as_bytes()),
                ("helper.ts", helper.as_bytes()),
                ("vitest.config.ts", b"export default {}\n"),
                ("vite.config.ts", undecodable),
            ],
            1,
            true,
        ),
    ]
}
