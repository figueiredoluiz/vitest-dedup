//! Consumer-side checks for SARIF path references, independent of the reporter encoder.

/// Decode a URI path once, rejecting raw non-ASCII, URI delimiters and malformed escapes.
pub fn decode_path(uri: &str) -> String {
    assert!(uri.is_ascii(), "URI must encode UTF-8 bytes: {uri:?}");
    assert!(!uri.contains(['#', '?', ' ', '[', ']', ':', '\\']));
    let mut bytes = uri.bytes();
    let mut decoded = Vec::new();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let digits = [
                bytes.next().expect("percent high digit"),
                bytes.next().expect("percent low digit"),
            ];
            assert!(
                digits.iter().all(u8::is_ascii_hexdigit),
                "hex digits required: {uri:?}"
            );
            let hex = std::str::from_utf8(&digits).unwrap();
            decoded.push(u8::from_str_radix(hex, 16).expect("valid percent escape"));
        } else {
            decoded.push(byte);
        }
    }
    String::from_utf8(decoded).expect("decoded path must be UTF-8")
}

#[test]
fn decoder_rejects_non_hex_or_incomplete_percent_escapes() {
    assert_eq!(decode_path("a%2Bb%F0%9F%98%80"), "a+b😀");
    for uri in ["%+f", "% f", "%gg", "%", "%1", "%FF", "plain?query"] {
        assert!(
            std::panic::catch_unwind(|| decode_path(uri)).is_err(),
            "{uri}"
        );
    }
}
