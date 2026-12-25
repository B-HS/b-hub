use axum::http::HeaderValue;
use percent_encoding::{AsciiSet, CONTROLS, NON_ALPHANUMERIC, utf8_percent_encode};

/// The characters that `encodeURIComponent` escapes, which is what clients expect in addresses and file names.
pub const COMPONENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'!')
    .remove(b'~')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')');

/// Writes an address that came from a request into a header. Headers take only visible characters, so the others are escaped.
pub fn location(address: &str) -> HeaderValue {
    let address = utf8_percent_encode(address, CONTROLS).to_string();
    address.parse().expect("only visible characters are left")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_every_address_into_a_header() {
        for (address, expected) in [
            ("https://a.test/x?q=%20&y=1#z", "https://a.test/x?q=%20&y=1#z"),
            ("/manage?q=\"a b\"", "/manage?q=\"a b\""),
            ("https://a.test/?q=한", "https://a.test/?q=%ED%95%9C"),
            ("https://a.test/a\r\nSet-Cookie: b=1", "https://a.test/a%0D%0ASet-Cookie: b=1"),
            ("/\t\u{7f}", "/%09%7F"),
        ] {
            assert_eq!(location(address), expected, "{address:?}");
        }
    }
}
