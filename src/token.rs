use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use chrono::TimeDelta;
use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::time::Timestamp;

const TOKEN_BYTES: usize = 32;
const SHORT_TOKEN_BYTES: usize = 16;
/// How far the stored time of the last use may be behind, so that not every request writes to the database.
pub const LAST_USED_PRECISION: TimeDelta = TimeDelta::minutes(5);

/// Creates a random token. Only its [`hash`] is stored, so the token itself is shown once.
pub fn generate() -> String {
    random_hex::<TOKEN_BYTES>()
}

/// Creates a random token for addresses that people copy.
pub fn generate_short() -> String {
    random_hex::<SHORT_TOKEN_BYTES>()
}

/// Creates a random token that says by its beginning what it is for.
pub fn generate_with(prefix: &str) -> String {
    format!("{prefix}{}", BASE64_URL_SAFE_NO_PAD.encode(random_bytes::<TOKEN_BYTES>()))
}

fn random_hex<const LENGTH: usize>() -> String {
    hex::encode(random_bytes::<LENGTH>())
}

pub fn random_bytes<const LENGTH: usize>() -> [u8; LENGTH] {
    let mut bytes = [0; LENGTH];
    getrandom::fill(&mut bytes).expect("the operating system provides randomness");
    bytes
}

/// Whether the time of the last use has to be stored again.
pub fn is_use_outdated(last_used_at: Option<Timestamp>, now: Timestamp) -> bool {
    last_used_at.is_none_or(|last_used_at| now - last_used_at >= LAST_USED_PRECISION)
}

pub fn hash(token: &str) -> String {
    hex::encode(Sha256::digest(token))
}

/// Signs a text. Whoever knows the secret can check with it that the text is still the same.
pub fn mac(text: &str, secret: &str) -> Hmac<Sha256> {
    let mut mac = Hmac::new_from_slice(secret.as_bytes()).expect("keys of any length are valid");
    mac.update(text.as_bytes());
    mac
}

/// Compares secrets without revealing through timing where they differ.
pub fn is_same_secret(provided: &str, expected: &str) -> bool {
    !expected.is_empty() && bool::from(Sha256::digest(provided).ct_eq(&Sha256::digest(expected)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_the_last_use_only_now_and_then() {
        let now = Timestamp::now();
        assert!(is_use_outdated(None, now));
        assert!(is_use_outdated(Some(now - LAST_USED_PRECISION), now));
        assert!(!is_use_outdated(Some(now - TimeDelta::minutes(4)), now));
    }

    #[test]
    fn hashes_to_the_hex_digest_stored_by_the_original_server() {
        assert_eq!(hash("abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn generates_distinct_tokens() {
        assert_eq!(generate().len(), TOKEN_BYTES * 2);
        assert_ne!(generate(), generate());
        assert_eq!(generate_with("rbms_").len(), "rbms_".len() + 43);
        assert!(generate_with("rbms_").starts_with("rbms_"));
    }

    #[test]
    fn never_accepts_an_unconfigured_secret() {
        assert!(is_same_secret("secret", "secret"));
        assert!(!is_same_secret("secret", "other"));
        assert!(!is_same_secret("", ""));
    }
}
