use std::sync::Arc;

use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

pub const FIELD: &str = "_csrf";

/// Proves that a form was sent from a page of this server, because no other site can read the token in it.
#[derive(Clone)]
pub struct Csrf(Arc<str>);

impl Csrf {
    pub fn new(secret: &str) -> Self {
        Self(secret.into())
    }

    pub fn token(&self, user_id: &str) -> String {
        hex::encode(self.mac(user_id).finalize().into_bytes())
    }

    pub fn is_valid(&self, token: &str, user_id: &str) -> bool {
        hex::decode(token).is_ok_and(|token| self.mac(user_id).verify_slice(&token).is_ok())
    }

    fn mac(&self, user_id: &str) -> Hmac<Sha256> {
        let mut mac = Hmac::new_from_slice(self.0.as_bytes()).expect("keys of any length are valid");
        mac.update(user_id.as_bytes());
        mac
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_the_token_of_the_same_user() {
        let csrf = Csrf::new("secret");
        let token = csrf.token("a");
        assert!(csrf.is_valid(&token, "a"));
        assert!(!csrf.is_valid(&token, "b"));
        assert!(!csrf.is_valid("", "a"));
        assert!(!csrf.is_valid(&token[..62], "a"));
    }
}
