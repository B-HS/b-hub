use std::borrow::Cow;

use axum::http::HeaderValue;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};

const MAX_CHARS: usize = 255;
const FALLBACK: &str = "file";
/// The characters that `encodeURIComponent` escapes, which is how clients decode the name.
const COMPONENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'!')
    .remove(b'~')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')');

/// Makes a file name sent by a client safe to store and to repeat in headers. Directories are dropped.
pub fn sanitize(name: &str) -> String {
    let decoded = percent_decode_str(name).decode_utf8().unwrap_or(Cow::Borrowed(name));
    let base = decoded.rsplit(['/', '\\']).next().unwrap_or_default();
    let safe: String = base
        .replace("..", "")
        .chars()
        .filter(|char| !char.is_ascii_control() && *char != '"')
        .collect();
    let safe = safe.trim();
    if safe.is_empty() {
        return FALLBACK.to_owned();
    }
    safe.chars().take(MAX_CHARS).collect()
}

/// Creates a `Content-Disposition` value that makes browsers save a file under its name.
pub fn attachment(name: &str) -> HeaderValue {
    let name = utf8_percent_encode(name, COMPONENT);
    HeaderValue::from_str(&format!("attachment; filename=\"{name}\"")).expect("escaped names are valid")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_only_the_safe_part() {
        for (name, expected) in [
            ("사진.png", "사진.png"),
            ("..%2F..%2Fetc%2Fpasswd", "passwd"),
            (r"C:\temp\a.txt", "a.txt"),
            ("a\"b\r\nc.txt", "abc.txt"),
            ("100%.txt", "100%.txt"),
            ("  ..  ", "file"),
            ("", "file"),
        ] {
            assert_eq!(sanitize(name), expected, "{name}");
        }
        assert_eq!(sanitize(&"가".repeat(300)).chars().count(), 255);
    }

    #[test]
    fn escapes_names_in_headers() {
        assert_eq!(attachment("a 가\".txt"), "attachment; filename=\"a%20%EA%B0%80%22.txt\"");
    }
}
