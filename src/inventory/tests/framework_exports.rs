use super::*;

/// A name re-exported directly from the API's module is the API in its importers, unless another
/// source wins it: a name spelled beside the star, or a star before it. Nothing else adds a site.
#[test]
fn the_api_re_exported_from_its_own_module_is_the_api() {
    let found = |utility: &str, read: &str| -> Vec<String> {
        let files = [
            ("utility.ts", utility),
            ("barrel.ts", "export * from './utility'"),
            ("named.ts", "export { test as check } from './utility'"),
            ("other.ts", "export const value = 1"),
            ("holder.ts", "export function test() {}"),
        ];
        sites(read, &files, false)
            .into_iter()
            .map(|site| site.split(':').next().unwrap().to_owned())
            .collect()
    };
    let call = "import { test } from './utility'\ntest('x', () => {})";
    assert_framework_reexport_sites(call, found);
    assert_ambiguous_reexport_sites(call, found);
    for (utility, read) in [
        (
            "export { expect, vi } from 'vitest'",
            "import { expect } from './utility'\nexpect(1)",
        ),
        (
            "export * from 'vitest'",
            "import { expect } from './utility'\nexpect(1)",
        ),
        (
            "export * as api from 'vitest'",
            "import { api } from './utility'\napi.expect(1)",
        ),
        ("export { test } from 'other'", call),
        ("export type { test } from 'vitest'", call),
        ("export { type test } from 'vitest'", call),
        ("export type * from 'vitest'", call),
        (
            "export type * as api from 'vitest'",
            "import { api } from './utility'\napi.test('x', () => {})",
        ),
    ] {
        assert_eq!(found(utility, read), Vec::<String>::new(), "{utility}");
    }
}

fn assert_framework_reexport_sites(call: &str, found: impl Fn(&str, &str) -> Vec<String>) {
    for (utility, read, site) in [
        ("export { test } from 'vitest'", call, "test@2"),
        ("export { it as test } from 'vitest'", call, "test@2"),
        ("export * from 'vitest'", call, "test@2"),
        (
            "export * from 'vitest'\nexport * from './other'",
            call,
            "test@2",
        ),
        (
            "export * from 'vitest'\nexport * from './holder'",
            call,
            "test@2",
        ),
        (
            "export type * from './other'\nexport * from 'vitest'",
            call,
            "test@2",
        ),
        (
            "export * from 'vitest'\nexport const other = 1",
            call,
            "test@2",
        ),
        (
            "export * from 'vitest'",
            "import { beforeEach } from './utility'\nbeforeEach(() => {})",
            "BeforeEach@2",
        ),
        (
            "export * from 'vitest'",
            "import { test } from './barrel'\ntest('x', () => {})",
            "test@2",
        ),
        (
            "export { test } from 'vitest'",
            "import { check } from './named'\ncheck('x', () => {})",
            "test@2",
        ),
        (
            "export * as api from 'vitest'",
            "import { api } from './utility'\napi.test('x', () => {})",
            "test@2",
        ),
    ] {
        assert_eq!(found(utility, read), [site], "{utility}");
    }
}

fn assert_ambiguous_reexport_sites(call: &str, found: impl Fn(&str, &str) -> Vec<String>) {
    for utility in [
        "export * from './other'\nexport * from 'vitest'",
        "export * from 'react'\nexport * from 'vitest'",
        "export * from 'vitest'\nexport function test() {}",
        "export * from 'vitest'\ntype o = 1\nexport { o as test }",
    ] {
        assert_eq!(found(utility, call), ["wrapper@2"], "{utility}");
    }
}
