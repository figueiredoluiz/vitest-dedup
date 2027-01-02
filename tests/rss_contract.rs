//! Native peak measurements must retain a plausible byte scale rather than raw kilobytes.
#[path = "../src/rss.rs"]
mod rss;

/// A running integration executable has more than one MiB of peak resident memory.
#[test]
#[cfg(unix)]
fn peak_rss_is_a_nonzero_byte_measurement() {
    let bytes = rss::peak_bytes().expect("Unix peak RSS reader");
    assert!(
        bytes > 1024 * 1024,
        "peak RSS is implausibly small in bytes: {bytes}"
    );
}

/// Unsupported peak readers expose absence rather than a fabricated zero reading.
#[test]
#[cfg(not(unix))]
fn peak_rss_is_explicitly_unavailable() {
    assert_eq!(rss::peak_bytes(), None);
}
