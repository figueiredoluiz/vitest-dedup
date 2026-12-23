use super::*;

#[test]
fn forwarded_load_events_keep_exact_producers_until_the_limit() {
    let paths: Vec<_> = (0..MAX_TRACKED_PROVIDERS)
        .map(|index| PathBuf::from(format!("provider-{index}.js")))
        .collect();
    let mut events = Some(BTreeSet::new());
    forward_load_events(&mut events, Some(&paths));
    forward_load_events(&mut events, Some(&paths[..1]));
    assert_eq!(events, Some(paths.into_iter().collect()));

    let overflow = [PathBuf::from("overflow.js"), PathBuf::from("later.js")];
    forward_load_events(&mut events, Some(&overflow));
    assert_eq!(events, None);
    insert_load_event(&mut events, Path::new("later.js"));
    assert_eq!(events, None);
}

#[test]
fn an_opaque_forwarded_load_invalidates_exact_producers() {
    let mut events = Some(BTreeSet::from([PathBuf::from("provider.js")]));
    forward_load_events(&mut events, None);
    assert_eq!(events, None);
}
