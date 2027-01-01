//! Context setup and configuration text each contribute to the published bucket.
use vitest_dedup::memory::{ContextFieldBytes, HeapBytes};
use vitest_dedup::model::{Context, HookGuard, HookGuardKind, HookGuards};

/// Neither setup identity nor configuration identity may disappear or be charged twice.
#[test]
fn setup_and_config_scope_have_independent_exact_costs() {
    let mut context = Context::default();
    assert_eq!(ContextFieldBytes::of(&context).total(), 0);
    context.module_setup = vec!["owned setup text".into()];
    let setup = context.module_setup.heap_bytes();
    assert!(setup > 0);
    assert_eq!(ContextFieldBytes::of(&context).module_setup, setup);
    assert_eq!(ContextFieldBytes::of(&context).total(), setup);
    context.config_scope = Some("owned project configuration".into());
    let config = context.config_scope.as_ref().unwrap().heap_bytes();
    assert!(config > 0);
    assert_eq!(ContextFieldBytes::of(&context).module_setup, setup + config);
    assert_eq!(ContextFieldBytes::of(&context).total(), setup + config);
    assert_eq!(context.heap_bytes(), setup + config);
    context.module_setup.clear();
    // Clearing retains the Vec allocation, and the real heap owner still accounts for it.
    let allocation = context.module_setup.heap_bytes();
    assert_eq!(
        ContextFieldBytes::of(&context).module_setup,
        allocation + config
    );
    context.module_setup.shrink_to_fit();
    assert_eq!(ContextFieldBytes::of(&context).total(), config);
}

/// Moving the allocation preserves its actual capacities; cloning or allocator rounding cannot
/// supply the expected byte count accidentally.
#[test]
fn guard_memory_counts_the_moved_vector_and_string_allocations() {
    let mut text = String::with_capacity(80);
    text.push_str("owned guard");
    let text_bytes = text.capacity();
    let mut guards = Vec::with_capacity(5);
    guards.push(HookGuard {
        kind: HookGuardKind::TryBlock,
        condition: None,
    });
    guards.push(HookGuard {
        kind: HookGuardKind::IfConsequent,
        condition: Some(text),
    });
    let vector_bytes = guards.capacity() * std::mem::size_of::<HookGuard>();
    let encoded = serde_json::to_string(&guards).unwrap();
    let stored: HookGuards = guards.into();
    assert_eq!(
        stored.heap_bytes(),
        std::mem::size_of::<Vec<HookGuard>>() + vector_bytes + text_bytes
    );
    assert_eq!(serde_json::to_string(&stored).unwrap(), encoded);
    assert_eq!(HookGuards::default().heap_bytes(), 0);
}
