//! Lets clients keep what they have as long as it does not change.

use axum::http::{
    HeaderMap, HeaderValue,
    header::{ETAG, HeaderName, IF_NONE_MATCH},
};
use sha2::{Digest, Sha256};

use crate::extract::header;

const LENGTH: usize = 32;

/// Identifies content.
pub fn fingerprint(content: impl AsRef<[u8]>) -> String {
    let mut fingerprint = hex::encode(Sha256::digest(content));
    fingerprint.truncate(LENGTH);
    fingerprint
}

/// Tells a client the fingerprint. It is weak, because the content may be compressed on the way.
pub fn etag(fingerprint: &str) -> (HeaderName, HeaderValue) {
    let etag = HeaderValue::from_str(&format!("W/\"{fingerprint}\"")).expect("hashes are valid header values");
    (ETAG, etag)
}

/// Whether a client already has the content with this fingerprint.
pub fn is_unchanged(headers: &HeaderMap, fingerprint: &str) -> bool {
    let known = header(headers, IF_NONE_MATCH.as_str()).unwrap_or_default();
    known
        .split(',')
        .map(str::trim)
        .any(|tag| tag == "*" || tag.strip_prefix("W/").unwrap_or(tag).trim_matches('"') == fingerprint)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_known_versions() {
        let headers = |tags: &'static str| HeaderMap::from_iter([(IF_NONE_MATCH, HeaderValue::from_static(tags))]);
        for tags in [r#""abc""#, r#"W/"abc""#, r#""x", W/"abc""#, "*"] {
            assert!(is_unchanged(&headers(tags), "abc"), "{tags}");
        }
        assert!(!is_unchanged(&headers(r#""x""#), "abc"));
        assert!(!is_unchanged(&HeaderMap::new(), "abc"));
    }

    #[test]
    fn recognizes_what_it_sent() {
        let fingerprint = fingerprint("content");
        let (_, etag) = etag(&fingerprint);
        assert!(is_unchanged(&HeaderMap::from_iter([(IF_NONE_MATCH, etag)]), &fingerprint));
    }
}
