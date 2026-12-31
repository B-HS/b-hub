//! Proves to Apple that the hub is allowed to ask, with a key that Apple has handed out once.

use std::sync::{Mutex, PoisonError};

use aws_lc_rs::{
    rand::SystemRandom,
    signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair},
};
use base64::{
    Engine,
    prelude::{BASE64_STANDARD, BASE64_URL_SAFE_NO_PAD},
};
use chrono::TimeDelta;
use serde_json::json;

use crate::{config::AppleKey, time::Timestamp};

const TOKEN_LASTS: TimeDelta = TimeDelta::hours(1);
/// A token that ends while Apple reads it is of no use. For pushes, Apple wants a new one after 20 minutes at the earliest.
const TOKEN_ENDS_EARLY: TimeDelta = TimeDelta::minutes(5);

pub struct Signer {
    key: EcdsaKeyPair,
    names: AppleKey,
    /// What Apple knows a service of its own by. Pushes go without one.
    service_id: Option<String>,
    token: Mutex<Option<(String, Timestamp)>>,
}

impl Signer {
    /// Returns nothing when the key is none.
    pub fn new(names: AppleKey, service_id: Option<String>) -> Option<Self> {
        let key = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &content_of(&names.private_key)?).ok()?;
        Some(Self {
            key,
            names,
            service_id,
            token: Mutex::default(),
        })
    }

    /// Goes on with the last token as long as it lasts.
    pub fn token(&self, now: Timestamp) -> String {
        let mut known = self.token.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((token, end)) = &*known
            && now + TOKEN_ENDS_EARLY < *end
        {
            return token.clone();
        }
        let end = now + TOKEN_LASTS;
        let token = self.sign(now, end);
        *known = Some((token.clone(), end));
        token
    }

    fn sign(&self, now: Timestamp, end: Timestamp) -> String {
        let AppleKey { team_id, key_id, .. } = &self.names;
        let mut header = json!({ "alg": "ES256", "kid": key_id });
        let mut claims = json!({ "iss": team_id, "iat": now.millis() / 1000 });
        if let Some(service_id) = &self.service_id {
            header["id"] = json!(format!("{team_id}.{service_id}"));
            claims["exp"] = json!(end.millis() / 1000);
            claims["sub"] = json!(service_id);
        }
        let [header, claims] = [header, claims].map(|part| BASE64_URL_SAFE_NO_PAD.encode(part.to_string()));
        let signed = format!("{header}.{claims}");
        let signature = self.key.sign(&SystemRandom::new(), signed.as_bytes()).expect("the key can sign");
        format!("{signed}.{}", BASE64_URL_SAFE_NO_PAD.encode(signature.as_ref()))
    }
}

/// Reads a key as the file from Apple has it. Settings have only one line, so its lines may also be joined, or parted by `\n`.
fn content_of(key: &str) -> Option<Vec<u8>> {
    let content: String = key
        .replace("\\n", "\n")
        .replace("-----BEGIN PRIVATE KEY-----", "")
        .replace("-----END PRIVATE KEY-----", "")
        .split_whitespace()
        .collect();
    BASE64_STANDARD.decode(content).ok()
}

/// A key that nobody else has, as Apple writes it.
#[cfg(test)]
pub fn new_apple_key() -> AppleKey {
    let content = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &SystemRandom::new()).unwrap();
    let content = BASE64_STANDARD.encode(content.as_ref());
    AppleKey {
        team_id: "TEAM".to_owned(),
        key_id: "KEY".to_owned(),
        private_key: format!("-----BEGIN PRIVATE KEY-----\\n{content}\\n-----END PRIVATE KEY-----"),
    }
}

#[cfg(test)]
mod tests {
    use aws_lc_rs::signature::{ECDSA_P256_SHA256_FIXED, KeyPair, UnparsedPublicKey};
    use serde_json::Value;

    use super::*;

    /// What is in a token, after its signature was checked.
    fn read(signer: &Signer, token: &str) -> [Value; 2] {
        let (signed, signature) = token.rsplit_once('.').unwrap();
        let signature = BASE64_URL_SAFE_NO_PAD.decode(signature).unwrap();
        let public = UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, signer.key.public_key().as_ref());
        public.verify(signed.as_bytes(), &signature).unwrap();
        let (header, claims) = signed.split_once('.').unwrap();
        [header, claims].map(|part| serde_json::from_slice(&BASE64_URL_SAFE_NO_PAD.decode(part).unwrap()).unwrap())
    }

    #[test]
    fn signs_as_apple_wants_it() {
        let signer = Signer::new(new_apple_key(), Some("net.example.weather".to_owned())).unwrap();
        let now = Timestamp::now();
        let token = signer.token(now);
        assert_eq!(signer.token(now + TimeDelta::minutes(50)), token);
        assert_ne!(signer.token(now + TimeDelta::minutes(56)), token);
        let start = now.millis() / 1000;
        assert_eq!(
            read(&signer, &token),
            [
                json!({ "alg": "ES256", "kid": "KEY", "id": "TEAM.net.example.weather" }),
                json!({ "iss": "TEAM", "iat": start, "exp": start + 3600, "sub": "net.example.weather" })
            ]
        );
        let signer = Signer::new(new_apple_key(), None).unwrap();
        assert_eq!(
            read(&signer, &signer.token(now)),
            [json!({ "alg": "ES256", "kid": "KEY" }), json!({ "iss": "TEAM", "iat": start })]
        );
    }

    #[test]
    fn reads_no_other_keys() {
        for wrong in ["", "nonsense", "-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----"] {
            let key = AppleKey {
                private_key: wrong.to_owned(),
                ..new_apple_key()
            };
            assert!(Signer::new(key, None).is_none(), "{wrong}");
        }
    }
}
