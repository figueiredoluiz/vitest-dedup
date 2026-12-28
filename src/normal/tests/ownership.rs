use super::*;
use crate::framework::Registers;

const KNOWN: &str = include_str!("../../../fixtures/oracle/hook-ownership/known.test.ts");
const DEFERRED: &str = include_str!("../../../fixtures/oracle/hook-ownership/deferred.test.ts");
const EAGER: &str = include_str!("../../../fixtures/oracle/hook-ownership/eager.test.ts");
const RUNNER: &str = include_str!("../../../fixtures/oracle/hook-ownership/runner.ts");

/// A class field can register under its constructor's caller rather than its lexical owner.
#[test]
fn class_initializers_have_no_lexically_proved_owner() {
    let source = include_str!("../../../fixtures/oracle/hook-ownership/class.test.ts");
    with_normalizer(source, &[], false, |normalizer, _, found| {
        assert_eq!(scopes(normalizer, hooks(found, 1)[0]), None);
    });
}

/// The same owned fact serves module and explicitly authorized invocation roots.
fn scopes(normalizer: &Normalizer<'_>, node: NodeId) -> Option<Vec<NodeId>> {
    normalizer
        .tree
        .collection_owner(node, normalizer.registration_root, |callback| {
            normalizer.structure.suites.contains_key(&callback)
        })
        .map(|owner| {
            assert_eq!(owner.root, normalizer.registration_root);
            owner.callbacks
        })
}

/// Require the inventoried hook population before querying ownership.
fn hooks(found: &Inventory, count: usize) -> Vec<NodeId> {
    let hooks: Vec<_> = found
        .sites
        .iter()
        .filter_map(|site| {
            matches!(site.kind, SiteKind::Registers(Registers::Hook(_))).then_some(site.node)
        })
        .collect();
    assert_eq!(hooks.len(), count);
    hooks
}

/// Recorded suites retain their outer-to-inner ownership and module hooks retain file scope.
#[test]
fn known_hook_owners_retain_module_and_suite_paths() {
    with_normalizer(KNOWN, &[], false, |normalizer, _, found| {
        let hooks = hooks(found, 4);
        assert_eq!(scopes(normalizer, hooks[0]), Some(vec![]));
        assert_eq!(scopes(normalizer, hooks[1]), Some(vec![]));
        let nested = scopes(normalizer, hooks[2]).unwrap();
        assert_eq!(nested.len(), 1);
        assert_eq!(scopes(normalizer, hooks[3]), Some(nested));
    });
}

/// A method's spelling cannot prove that it executes its callback while registering.
#[test]
fn arbitrary_iteration_callbacks_have_no_proved_hook_owner() {
    for source in [DEFERRED, EAGER] {
        with_normalizer(source, &[], false, |normalizer, _, found| {
            for hook in hooks(found, 2) {
                assert_eq!(scopes(normalizer, hook), None);
            }
        });
    }
}

/// One authorized invocation never assigns its ownership to an unrelated module registration.
#[test]
fn explicit_invocation_roots_confine_ownership() {
    let source = format!("{RUNNER}\ntest('outside',()=>expect(1).toBe(1))");
    crate::testing::project(&source, &[], false, |_, parsed, found, normalizer| {
        let crate::lang::Declaration::Function(function) = parsed
            .scopes
            .symbol(parsed.scopes.top_level("installHooks").unwrap())
            .declaration
        else {
            panic!("function declaration")
        };
        let framed = Normalizer::new(
            normalizer.path,
            parsed,
            normalizer.setting,
            normalizer.structure,
        )
        .for_registration(function, HashMap::new());
        let hooks = hooks(found, 1);
        assert_eq!(scopes(normalizer, hooks[0]), None);
        assert_eq!(scopes(&framed, hooks[0]), Some(vec![]));
        let outside = found
            .sites
            .iter()
            .find(|site| site.title.as_deref() == Some("outside"))
            .unwrap();
        assert_eq!(scopes(&framed, outside.node), None);
    });
}

/// Generated values and source forms cannot erase or add a recorded suite in the path.
#[test]
fn hook_scope_depth_alias_and_callback_forms_preserve_ownership() {
    let mut checked = 0;
    for depth in 0..4 {
        for aliased in [false, true] {
            for function in [false, true] {
                let import = if aliased {
                    "beforeEach as setup"
                } else {
                    "beforeEach"
                };
                let hook = if aliased { "setup" } else { "beforeEach" };
                let callback = if function { "function()" } else { "() =>" };
                let mut source = format!("import {{ {import}, describe, test }} from 'vitest';\n");
                for level in 0..depth {
                    source.push_str(&format!("describe('s{level}',{callback}{{"));
                }
                source.push_str(&format!("{hook}(()=>{{}});test('test',()=>{{}});"));
                source.push_str(&"});".repeat(depth));
                with_normalizer(&source, &[], false, |normalizer, _, found| {
                    let hook = hooks(found, 1)[0];
                    let path = scopes(normalizer, hook).unwrap();
                    assert_eq!(path.len(), depth);
                });
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 16);
}

/// A known inner suite cannot hide an unrecorded function between it and the collection root.
#[test]
fn nested_unknown_callbacks_do_not_borrow_suite_ownership() {
    let source = "import {beforeEach,describe} from 'vitest';
        describe('outer',()=>{ function later(){describe('inner',()=>{beforeEach(()=>{})})} });";
    with_normalizer(source, &[], false, |normalizer, _, found| {
        assert_eq!(normalizer.structure.suites.len(), 2);
        assert_eq!(scopes(normalizer, hooks(found, 1)[0]), None);
    });
}

/// Shared ancestry queries stay iterative and do not revisit wrappers as depth and width grow.
#[test]
fn ownership_walk_is_linear_in_depth_and_query_count() {
    on_half_stack(|| {
        let depth = 40;
        let width = 32;
        let mut source = "import {beforeEach,describe} from 'vitest';".to_owned();
        source.push_str(&"describe('nested',()=>{".repeat(depth));
        source.push_str(&"beforeEach((()=>{}) as (()=>void));".repeat(width));
        source.push_str(&"});".repeat(depth));
        with_normalizer(&source, &[], false, |normalizer, tree, found| {
            let hooks = hooks(found, width);
            crate::lang::OWNER_ANCESTOR_STEPS.with(|steps| steps.set(0));
            for hook in hooks {
                let owner = scopes(normalizer, hook).unwrap();
                assert_eq!(owner.len(), depth);
                for pair in owner.windows(2) {
                    assert!(tree.span(pair[0]).contains(tree.span(pair[1])));
                }
            }
            let steps = crate::lang::OWNER_ANCESTOR_STEPS.with(|steps| steps.get());
            assert!(steps >= width * depth);
            assert!(steps <= width * (depth * 5 + 8), "{steps}");
        });
    });
}
