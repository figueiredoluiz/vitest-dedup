//! bookkeeping CLI unit contracts.
use super::*;

/// Both passes admit an exact fit and preserve previously charged retained data.
#[test]
fn extraction_roof_includes_the_retained_suppression_index() {
    use vitest_dedup::memory::{HeapBytes, MemoryRoof};
    let engine = vitest_dedup::corpus::Engine::default();
    let mut index = modes::InlineSuppressionIndex::default();
    index.scan(
        "// vitest-dedup-disable-next-line example\ntest()",
        Path::new("unit.test.ts"),
    );
    let previous = 31;
    let measured = engine.heap_bytes() + index.heap_bytes() + previous;
    for (limit, exceeded) in [(measured, false), (measured - 1, true)] {
        let mut roof = MemoryRoof::new(Some(limit as u64));
        roof.charge(&[], previous);
        assert_eq!(
            extraction_exceeds_roof(&roof, &engine, &index, || None),
            exceeded
        );
    }
    assert!(!extraction_exceeds_roof(
        &MemoryRoof::new(None),
        &engine,
        &index,
        || panic!("disabled roof sampled RSS")
    ));
}
