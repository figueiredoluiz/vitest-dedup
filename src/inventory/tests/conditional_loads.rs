use super::super::ConditionalLoad;

/// Providers reached in any order fold into one ordered map, and a provider stands behind no
/// recorded load only while no statement that reaches it, on any route, records one.
#[test]
fn conditional_providers_merge_in_any_order() {
    use std::collections::BTreeMap;
    // The rule itself, over a plain map: what the states must agree with.
    let fold = |map: &mut BTreeMap<u64, bool>, provider: u64, recorded: bool| {
        map.entry(provider)
            .and_modify(|held| *held &= recorded)
            .or_insert(recorded);
    };
    // Two hundred reaches of up to 48 providers in a fixed scrambled order; every third reach
    // records the provider's load where it stands.
    let mut seed = 0x9e37_79b9u64;
    let mut order = Vec::new();
    for at in 0..200 {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        order.push(((seed >> 33) % 48, at % 3 == 0));
    }
    // Two routes, each taking part of the order, then both folded together.
    let (mut left, mut right) = (ConditionalLoad::None, ConditionalLoad::None);
    let (mut expected_left, mut expected_right) = (BTreeMap::new(), BTreeMap::new());
    for (at, (provider, recorded)) in order.iter().enumerate() {
        let (state, expected) = if at % 4 == 0 {
            (&mut right, &mut expected_right)
        } else {
            (&mut left, &mut expected_left)
        };
        state.absorb(&one(*recorded, *provider));
        fold(expected, *provider, *recorded);
    }
    assert_eq!(providers(&left), expected_left);
    assert_eq!(providers(&right), expected_right);
    let (mut both, mut expected_both) = (left.clone(), expected_left.clone());
    for (provider, recorded) in &expected_right {
        fold(&mut expected_both, *provider, *recorded);
    }
    both.absorb(&right);
    assert_eq!(providers(&both), expected_both);
    // The fold does not depend on which side was reached first.
    let mut reversed = right.clone();
    reversed.absorb(&left);
    assert_eq!(providers(&reversed), expected_both);

    assert_one_recorded_provider_survives_namespace(&left, &expected_left);
}

fn assert_one_recorded_provider_survives_namespace(
    left: &ConditionalLoad,
    expected_left: &std::collections::BTreeMap<u64, bool>,
) {
    // A namespace re-export leaves every provider behind no recorded load, and one recorded
    // path clears exactly its own provider.
    let all = left.through_namespace();
    assert!(providers(&all).values().all(|held| *held));
    let cleared = *expected_left.keys().nth(expected_left.len() / 2).unwrap();
    let mut expected = expected_left.clone();
    expected.values_mut().for_each(|held| *held = true);
    expected.insert(cleared, false);
    let mut one_cleared = all;
    one_cleared.absorb(&one(false, cleared));
    assert_eq!(providers(&one_cleared), expected);
}

fn one(through_namespace: bool, provider: u64) -> ConditionalLoad {
    ConditionalLoad::One {
        through_namespace,
        provider,
    }
}

fn providers(state: &ConditionalLoad) -> std::collections::BTreeMap<u64, bool> {
    match state {
        ConditionalLoad::Multiple { providers, .. } => providers.clone(),
        other => panic!("distinct providers are a map: {other:?}"),
    }
}

#[test]
fn conditional_provider_limit_retains_accounting_and_refusal() {
    // Few providers still charge the map's root node, which holds eleven slots whatever it holds.
    let mut two = ConditionalLoad::None;
    two.absorb(&one(true, 1));
    two.absorb(&one(true, 2));
    use crate::memory::HeapBytes;
    assert_eq!(two.heap_bytes(), 14 * std::mem::size_of::<usize>());
    assert_eq!(one(true, 1).heap_bytes(), 0);

    // Past the cap the state keeps what it has and withholds and reports; a kept provider is
    // still cleared where a path records its load.
    let mut wide = ConditionalLoad::None;
    for provider in 0..=super::super::MAX_TRACKED_PROVIDERS as u64 {
        wide.absorb(&one(true, provider));
    }
    assert!(wide.withholds_unrecorded());
    assert_eq!(providers(&wide).len(), super::super::MAX_TRACKED_PROVIDERS);
    assert_eq!(wide.through_namespace(), wide);
    for provider in 0..super::super::MAX_TRACKED_PROVIDERS as u64 {
        wide.absorb(&one(false, provider));
    }
    assert!(
        wide.withholds_unrecorded(),
        "a provider past the cap may stand behind no recorded load"
    );
    // What another state stopped keeping stands behind no recorded load wherever it is folded.
    // The destination keeps a key of the wide state, so the fold stays under the cap and only
    // the carried flag withholds.
    let mut destination = one(false, 0);
    destination.absorb(&wide);
    assert!(destination.withholds_unrecorded());
}
