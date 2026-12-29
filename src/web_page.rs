//! Reads the text of web pages of others.

use std::sync::LazyLock;

use encoding_rs::{Encoding, UTF_8};
use regex::Regex;

/// Where a page names its encoding, unless the server did.
const HEAD_BYTES: usize = 2048;

static CHARSET_OF_TYPE: LazyLock<Regex> = LazyLock::new(|| pattern(r#"(?i)charset=["']?([\w-]+)"#));
static CHARSET_OF_PAGE: LazyLock<Regex> = LazyLock::new(|| pattern(r#"(?i)<meta[^>]+charset=["']?([\w-]+)"#));

fn pattern(pattern: &str) -> Regex {
    Regex::new(pattern).expect("the pattern is valid")
}

/// Reads a page in the encoding that it names.
pub fn decode(content: &[u8], content_type: Option<&str>) -> String {
    let named = |text: &str, pattern: &Regex| Encoding::for_label(pattern.captures(text)?[1].as_bytes());
    let encoding = content_type
        .and_then(|content_type| named(content_type, &CHARSET_OF_TYPE))
        .or_else(|| {
            let head = String::from_utf8_lossy(&content[..content.len().min(HEAD_BYTES)]);
            named(&head, &CHARSET_OF_PAGE)
        });
    encoding.unwrap_or(UTF_8).decode(content).0.into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_pages_in_their_encoding() {
        let text = "한글";
        let encoded = encoding_rs::EUC_KR.encode(text).0;
        assert_eq!(decode(&encoded, Some("text/html; charset=EUC-KR")), text);
        assert_eq!(decode(text.as_bytes(), Some("text/html; charset=unknown")), text);
        assert_eq!(decode(text.as_bytes(), None), text);
        let page = encoding_rs::EUC_KR.encode("<meta charset=\"euc-kr\">한글").0;
        assert!(decode(&page, None).ends_with(text));
    }
}
