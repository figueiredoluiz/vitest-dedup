//! Owned source fixtures for documentation contracts.
use super::*;

// ---------------------------------------------------------------------------------------------
// Shared fixtures. Built in a TempDir rather than read from `fixtures/`, deliberately: these
// contracts must keep holding no matter how the fixture corpus is edited, so nothing here may
// depend on a tree whose contents change independently of this file.
// ---------------------------------------------------------------------------------------------

/// Write distinct test bodies for documentation examples that require a clean analysis result.
pub(super) fn write_clean_fixture(dir: &Path) {
    fs::write(
        dir.join("clean.test.ts"),
        r#"
import { test, expect } from 'vitest'

test('adds one and one', () => {
  expect(1 + 1).toBe(2)
})

test('multiplies two and three', () => {
  expect(2 * 3).toBe(6)
})
"#,
    )
    .unwrap();
}

/// Two tests with byte-identical bodies and different titles: a textbook `duplicate-test` (Error
/// by default), and nothing else -- titles differ, so `duplicate-test-name` must not also fire.
pub(super) fn write_duplicate_fixture(dir: &Path) {
    fs::write(
        dir.join("dup.test.ts"),
        r#"
import { test, expect } from 'vitest'

test('adds one and one', () => {
  expect(1 + 1).toBe(2)
})

test('adds one and one again', () => {
  expect(1 + 1).toBe(2)
})
"#,
    )
    .unwrap();
}

/// Two tests with identical structure differing only in literal values -- a `test.each` table
/// waiting to happen, and the `parameterization-candidate` trigger.
///
/// Note the bodies must be non-trivial: a recognized stub is excluded from comparison, so a
/// fixture built from `expect(true).toBe(true)` would produce no finding and silently check
/// nothing.
pub(super) fn write_parameterization_fixture(dir: &Path) {
    fs::write(
        dir.join("parameterization.test.ts"),
        r#"
import { test, expect } from 'vitest'
import { area } from './geometry'

test('area of a 2x3 rectangle', () => {
  expect(area(2, 3)).toBe(6)
})

test('area of a 4x5 rectangle', () => {
  expect(area(4, 5)).toBe(20)
})
"#,
    )
    .unwrap();
}

/// Two tests whose independent setup calls run in opposite order before an identical assertion:
/// same multiset of behavior events, different sequence, differing alpha body -- the
/// reordered-setup transformation `near-duplicate-test` bridges (`src/analysis.rs`'s module doc).
pub(super) fn write_near_duplicate_fixture(dir: &Path) {
    fs::write(
        dir.join("near-duplicate.test.ts"),
        r#"
import { test, expect } from 'vitest'
import { configureThing, seedThing, isReady } from './setup'

test('configures then seeds', () => {
  configureThing({ mode: 'test' })
  seedThing({ count: 3 })
  expect(isReady()).toBe(true)
})

test('seeds then configures', () => {
  seedThing({ count: 3 })
  configureThing({ mode: 'test' })
  expect(isReady()).toBe(true)
})
"#,
    )
    .unwrap();
}

/// The same alpha-equal body under an equivalent context, split across two files -- the exact
/// `duplicate-test` criteria `cross-file-duplicate` reports without the file-scoping restriction
/// (`src/analysis.rs`'s module doc). `duplicate-test` itself is file-scoped, so this pair produces
/// nothing under it; only `cross-file-duplicate` has anything to say about it, which since that
/// rule's default became `Warning` makes this fixture's finding observable in a default run.
pub(super) fn write_cross_file_duplicate_fixture(dir: &Path) {
    fs::write(
        dir.join("cross-file-a.test.ts"),
        r#"
import { test, expect } from 'vitest'

test('adds one and one in file a', () => {
  expect(1 + 1).toBe(2)
})
"#,
    )
    .unwrap();
    fs::write(
        dir.join("cross-file-b.test.ts"),
        r#"
import { test, expect } from 'vitest'

test('adds one and one in file b', () => {
  expect(1 + 1).toBe(2)
})
"#,
    )
    .unwrap();
}

/// Write a shorter/longer behavior pair for the documented subsumed-test rule.
pub(super) fn write_subsumed_fixture(dir: &Path) {
    fs::write(
        dir.join("subsumed.test.ts"),
        r#"
import { test, expect } from 'vitest'

test('submits the order', () => {
  const order = buildOrder()
  order.submit()
  expect(order.status).toBe('sent')
})

test('submits and confirms the order', () => {
  const order = buildOrder()
  order.submit()
  expect(order.status).toBe('sent')
  order.confirm()
  expect(order.confirmed).toBe(true)
})
"#,
    )
    .unwrap();
}

/// Write matching suite fixtures for the duplicate-suite documentation contract.
pub(super) fn write_duplicate_suite_fixture(dir: &Path) {
    fs::write(
        dir.join("suite.test.ts"),
        r#"
import { describe, test, expect } from 'vitest'

describe('checkout', () => {
  test('shows the total', () => {
    const cart = buildCart()
    cart.refresh()
    expect(cart.total).toBe(90)
  })
})

describe('checkout', () => {
  test('shows the total', () => {
    const cart = buildCart()
    cart.refresh()
    expect(cart.total).toBe(90)
  })
})
"#,
    )
    .unwrap();
}

/// Write a parameterized test with repeated literal rows for the duplicate-each-row example.
pub(super) fn write_duplicate_each_row_fixture(dir: &Path) {
    fs::write(
        dir.join("each-row.test.ts"),
        r#"
import { test, expect } from 'vitest'

test.each([[2], [2]])('doubles %i', (input) => {
  expect(input * 2).toBeGreaterThan(0)
})
"#,
    )
    .unwrap();
}

/// The hook body overwrites a module binding with a constant, a body both engines prove
/// idempotent. `redundant-hook` does not report an ordinary call such as `connect('primary')`,
/// and the analyzer refuses a framework reset; this fixture must emit ONE finding so the
/// documented default severity can be read off a real report.
pub(super) fn write_redundant_hook_fixture(dir: &Path) {
    fs::write(
        dir.join("hook.test.ts"),
        r#"
import { describe, test, expect, beforeEach } from 'vitest'

let region = ''

describe('outer', () => {
  beforeEach(() => {
    region = 'primary'
  })

  test('monthly totals', () => {
    const rows = 4
    expect(rows).toBe(4)
  })

  describe('inner', () => {
    beforeEach(() => {
      region = 'primary'
    })

    test('regional totals', () => {
      const regions = ['north', 'south']
      expect(regions).toHaveLength(2)
    })
  })
})
"#,
    )
    .unwrap();
}

/// Write same-title tests with different bodies for the duplicate-name documentation example.
pub(super) fn write_name_collision_fixture(dir: &Path) {
    fs::write(
        dir.join("name-collision.test.ts"),
        r#"
import { test, expect } from 'vitest'

test('does something important', () => {
  expect(1 + 1).toBe(2)
})

test('does something important', () => {
  expect('a' + 'b').toBe('ab')
})
"#,
    )
    .unwrap();
}

/// A test registered inside `with (globalThis)` cannot be resolved, which makes it a reliable,
/// minimal way to produce a degraded (`incomplete`) run without touching the shared `fixtures/`
/// tree.
pub(super) fn write_degraded_fixture(dir: &Path) {
    fs::write(
        dir.join("degraded.test.ts"),
        r#"
import { test } from 'vitest'

with (globalThis) {
  test('hidden inside a with block', () => {})
}
"#,
    )
    .unwrap();
}

// =================================================================================================
// Contract 1: the exit-code table in README.md.
//
// Pinned because `--fail-on-incomplete` was documented as exit 2 and returned exit 1 (section 5b's
// own motivating example). The table is parsed once per test rather than cached, since each test
// must independently survive the table being reformatted or reordered.
// =================================================================================================
