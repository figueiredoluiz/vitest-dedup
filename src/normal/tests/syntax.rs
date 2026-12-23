use super::*;

/// TypeScript-only wrappers and annotations are erased before the code runs.
#[test]
fn typescript_wrappers_on_runtime_code_are_erased() {
    check(
        &format!(
            "{HEADER}test('a', () => {{ const y: number = (x as number)!; expect(y satisfies number).toBe(1) }})\n\
             test('b', () => {{ const y = x; expect(y).toBe(1) }})\n\
             test('c', () => {{ const y = x; expect(y).toBe(2) }})"
        ),
        &[],
        &[("a", "b")],
        &[("b", "c")],
    );
}

/// Type-level declarations are what a type test checks, so they stay.
#[test]
fn type_level_declarations_are_kept() {
    check(
        &format!(
            "{HEADER}test('a', () => {{ type T = {{ a: string }}; expectTypeOf<T>().toBeObject() }})\n\
             test('b', () => {{ type T = {{ a: string }}; expectTypeOf<T>().toBeObject() }})\n\
             test('c', () => {{ type T = {{ a: number }}; expectTypeOf<T>().toBeObject() }})\n\
             test('d', () => {{ interface I {{ a?: string }}; check<I>() }})\n\
             test('e', () => {{ interface I {{ a: string }}; check<I>() }})"
        ),
        &[],
        &[("a", "b")],
        &[("b", "c"), ("d", "e")],
    );
}

/// A parameter decorator runs, so it stays.
#[test]
fn parameter_decorators_are_kept() {
    check(
        &format!(
            "{HEADER}test('a', () => {{ class A {{ constructor(@Inject() x) {{}} }}; expect(make(A)).toBeTruthy() }})\n\
             test('b', () => {{ class A {{ constructor(@Inject() x) {{}} }}; expect(make(A)).toBeTruthy() }})\n\
             test('c', () => {{ class A {{ constructor(x) {{}} }}; expect(make(A)).toBeTruthy() }})"
        ),
        &[],
        &[("a", "b")],
        &[("b", "c")],
    );
}

/// A local's name is unobservable unless the body reads a function's name or prints it in a snapshot.
#[test]
fn locals_are_renamed_unless_a_name_is_observed() {
    check(
        &format!(
            "{HEADER}test('a', () => {{ const first = 1; expect(first).toBe(1) }})\n\
             test('b', () => {{ const other = 1; expect(other).toBe(1) }})\n\
             test('c', () => {{ function f() {{}}; expect(f.name).toBe('f') }})\n\
             test('d', () => {{ function g() {{}}; expect(g.name).toBe('f') }})\n\
             test('e', () => {{ class F {{}}; expect(new F()).toMatchSnapshot() }})\n\
             test('f', () => {{ class G {{}}; expect(new G()).toMatchSnapshot() }})"
        ),
        &[],
        &[("a", "b")],
        &[("c", "d"), ("e", "f")],
    );
}

/// A private name means one class's field, whatever it is spelled.
#[test]
fn private_names_are_scoped_per_class() {
    check(
        &format!(
            "{HEADER}test('a', () => {{ class A {{ #x = 1; #y = 2; get() {{ return this.#x }} }}; expect(new A().get()).toBe(1) }})\n\
             test('b', () => {{ class A {{ #p = 1; #q = 2; get() {{ return this.#p }} }}; expect(new A().get()).toBe(1) }})\n\
             test('c', () => {{ class A {{ #p = 1; #q = 2; get() {{ return this.#q }} }}; expect(new A().get()).toBe(1) }})"
        ),
        &[],
        &[("a", "b")],
        &[("b", "c")],
    );
}

/// Every spelling of one literal key names the same property, except `__proto__`.
#[test]
fn literal_property_keys_are_canonical() {
    check(
        &format!(
            "{HEADER}test('a', () => {{ expect({{ 'k': 1, 1: 2 }}.k).toBe(1) }})\n\
             test('b', () => {{ expect({{ k: 1, '1': 2 }}['k']).toBe(1) }})\n\
             test('c', () => {{ expect({{ ['k']: 1, [1]: 2 }}.k).toBe(1) }})\n\
             test('d', () => {{ expect({{ j: 1, 1: 2 }}.k).toBe(1) }})\n\
             test('e', () => {{ expect({{ __proto__: p }}).toBe(1) }})\n\
             test('f', () => {{ expect({{ ['__proto__']: p }}).toBe(1) }})\n\
             test('g', () => {{ expect(o[1e-7]).toBe(1) }})\n\
             test('h', () => {{ expect(o['0.0000001']).toBe(1) }})\n\
             test('i', () => {{ expect(o['1e-7']).toBe(1) }})\n\
             test('j', () => {{ expect(o[true]).toBe(1) }})\n\
             test('k', () => {{ expect(o[false]).toBe(1) }})"
        ),
        &[],
        &[("a", "b"), ("a", "c"), ("g", "i")],
        &[("a", "d"), ("e", "f"), ("g", "h"), ("j", "k")],
    );
}

/// A function that never reads its own `this` runs as an arrow does; a concise arrow returns its body.
#[test]
fn a_plain_function_is_an_arrow_and_a_concise_arrow_returns() {
    check(
        &format!(
            "{HEADER}test('a', function () {{ expect(xs.map((x) => x + 1)).toEqual([2]) }})\n\
             test('b', () => {{ expect(xs.map((x) => {{ return x + 1 }})).toEqual([2]) }})\n\
             test('c', function () {{ expect(this.xs).toEqual([2]) }})\n\
             test('d', () => {{ expect(this.xs).toEqual([2]) }})\n\
             test('e', () => {{ expect(xs.map((x) => {{ x + 1 }})).toEqual([2]) }})\n\
             test('f', () => {{ const f = function () {{}}; expect(new f()).toBeTruthy() }})\n\
             test('g', () => {{ const f = () => {{}}; expect(new f()).toBeTruthy() }})\n\
             test('h', () => {{ expect(construct(function () {{}})).toBeTruthy() }})\n\
             test('i', () => {{ expect(construct(() => {{}})).toBeTruthy() }})"
        ),
        &[],
        &[("a", "b")],
        &[("c", "d"), ("b", "e"), ("f", "g"), ("h", "i")],
    );
}

/// JSX text renders with its layout whitespace collapsed; an empty template is its string.
#[test]
fn jsx_whitespace_and_empty_templates_are_what_they_render() {
    check(
        &format!(
            "{HEADER}test('a', () => {{ render(<p>\n    hello\n    world\n  </p>); expect(`x`).toBe('y') }})\n\
             test('b', () => {{ render(<p>hello world</p>); expect('x').toBe('y') }})\n\
             test('c', () => {{ render(<p>hello  world</p>); expect('x').toBe('y') }})\n\
             test('d', () => {{ render(<p>hello world</p>); expect(`x${{1}}`).toBe('y') }})"
        ),
        &[],
        &[("a", "b")],
        &[("b", "c"), ("b", "d")],
    );
}
