use super::*;

/// Every export form names its declaration; a default export is its value.
#[test]
fn export_forms_carry_the_identity_of_what_they_export() {
    let helpers = "function inner() { return 1 }\n\
                   export { inner as viaSpecifier }\n\
                   export const constant = { a: 1 }\n\
                   export class Model { run() { return 1 } }\n\
                   export default function () { return 1 }";
    check(
        &format!(
            "{HEADER}import fallback, {{ viaSpecifier, constant, Model }} from './helpers'\n\
             import {{ viaSpecifier as again }} from './barrel'\n\
             import other from './other'\n\
             function local() {{ return 1 }}\n\
             const same = {{ a: 1 }}\n\
             class Local {{ run() {{ return 1 }} }}\n\
             test('specifier', () => {{ expect(viaSpecifier()).toBe(1) }})\n\
             test('reexport', () => {{ expect(again()).toBe(1) }})\n\
             test('local', () => {{ expect(local()).toBe(1) }})\n\
             test('constant', () => {{ expect(constant).toBeTruthy() }})\n\
             test('same', () => {{ expect(same).toBeTruthy() }})\n\
             test('class', () => {{ expect(new Model()).toBeTruthy() }})\n\
             test('local class', () => {{ expect(new Local()).toBeTruthy() }})\n\
             test('default', () => {{ expect(fallback()).toBe(1) }})\n\
             test('other default', () => {{ expect(other()).toBe(1) }})"
        ),
        &[
            ("helpers.ts", helpers),
            ("barrel.ts", "export { viaSpecifier } from './helpers'"),
            ("other.ts", "export default function () { return 2 }"),
        ],
        &[
            ("specifier", "local"),
            ("reexport", "local"),
            ("constant", "same"),
        ],
        // A class keeps its name, which `.name` and snapshots observe.
        &[
            ("default", "other default"),
            ("default", "local"),
            ("class", "local class"),
        ],
    );
}
