//! memory support for the process-level CLI contracts.

/// Require disjoint memory fields and their nested hook refinements to explain the total.
pub(super) fn assert_memory_breakdown(record: &serde_json::Value, retained: u64) {
    // The breakdown is what turns "memory grew" into "memory grew *here*". If it does not sum
    // to the total, a consumer cannot tell a field that grew from a field nobody accounted
    // for -- which is the exact failure this instrumentation exists to make impossible.
    let fields = record["fields"].as_object().unwrap();
    for name in [
        "body",
        "context",
        "suitePath",
        "title",
        "modifiers",
        "location",
        "spine",
        "scalars",
    ] {
        assert!(
            fields.contains_key(name),
            "the published breakdown must carry `{name}`: {record}"
        );
    }
    let summed: u64 = fields.values().map(|value| value.as_u64().unwrap()).sum();
    assert_eq!(
        summed, retained,
        "`fields` must be disjoint and exhaustive: {record}"
    );

    // `contextFields` refines `fields.context`, and `engineFields`
    // refines `fields.engine`, rather than adding to them; each carries a hooks bucket.
    let mut hooks = 0;
    for (refinement, parent) in [("contextFields", "context"), ("engineFields", "engine")] {
        let Some(refined) = record[refinement].as_object() else {
            continue;
        };
        let summed: u64 = refined.values().map(|value| value.as_u64().unwrap()).sum();
        assert_eq!(
            summed,
            fields[parent].as_u64().unwrap(),
            "`{refinement}` must sum to `fields.{parent}`, never to something else: {record}"
        );
        hooks += refined["hooks"].as_u64().unwrap();
    }
    assert!(
        hooks > 0,
        "this corpus has two `beforeEach` chains; empty hooks buckets would mean the largest \
             structure the engine retains is invisible to the breakdown: {record}"
    );
}
