//! Passwords of the accounts that games sign in with, stored in the form that better-auth writes.
//!
//! Every function here works for tens of milliseconds and takes 32 MiB, so it belongs in the background, where only few of them
//! may run at the same time.

use scrypt::Params;
use unicode_normalization::UnicodeNormalization;

use crate::token;

const LOG_COST: u8 = 14;
const BLOCK_SIZE: u32 = 16;
const PARALLELIZATION: u32 = 1;
const KEY_LENGTH: usize = 64;
/// The salt for a password that is compared with nothing.
const UNUSED_SALT: &str = "00000000000000000000000000000000";

/// Prepares a password for storage. The result differs each time.
pub fn hash(password: &str) -> String {
    let salt = token::generate_short();
    let key = derive(password, &salt);
    format!("{salt}:{key}")
}

/// Compares a password with a stored one. Without one the answer is always no, but takes as long.
pub fn verify(password: &str, stored: Option<&str>) -> bool {
    let Some((salt, key)) = stored.and_then(split) else {
        derive(password, UNUSED_SALT);
        return false;
    };
    token::is_same_secret(&derive(password, salt), key)
}

/// Finds the salt and the key, which nothing but a colon divides.
fn split(stored: &str) -> Option<(&str, &str)> {
    let mut parts = stored.split(':');
    let (salt, key) = (parts.next()?, parts.next()?);
    (!salt.is_empty() && !key.is_empty()).then_some((salt, key))
}

/// The salt is used as it is written, not as the bytes that its digits stand for.
fn derive(password: &str, salt: &str) -> String {
    let password: String = password.nfkc().collect();
    let cost = Params::new(LOG_COST, BLOCK_SIZE, PARALLELIZATION).expect("the cost is valid");
    let mut key = [0; KEY_LENGTH];
    scrypt::scrypt(password.as_bytes(), salt.as_bytes(), &cost, &mut key).expect("the length is valid");
    hex::encode(key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::golden;

    #[test]
    fn agrees_with_the_original() {
        for (input, output) in golden::cases(include_str!("../tools/compare/golden/rbms/password.json")) {
            let (password, stored) = (input["password"].as_str().unwrap(), input["hash"].as_str());
            assert_eq!(output, verify(password, stored), "{input}");
        }
    }

    #[test]
    fn recognizes_what_it_stored() {
        let stored = hash("비밀번호 1234");
        assert_ne!(stored, hash("비밀번호 1234"));
        assert_eq!(stored.len(), "00000000000000000000000000000000:".len() + KEY_LENGTH * 2);
        assert!(verify("비밀번호 1234", Some(&stored)));
        assert!(!verify("비밀번호 1235", Some(&stored)));
    }

    #[test]
    fn refuses_everyone_without_a_readable_password() {
        for stored in [None, Some(""), Some(":"), Some("salt"), Some("salt:"), Some(":key")] {
            assert!(!verify("", stored), "{stored:?}");
        }
    }
}
