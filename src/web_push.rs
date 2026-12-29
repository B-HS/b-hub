//! Messages for browsers that are closed, as the push services of their makers take them: RFC 8030, encrypted as RFC 8291 has it, and signed
//! as RFC 8292 has it.

use std::time::Duration;

use aws_lc_rs::{
    aead::{AES_128_GCM, Aad, LessSafeKey, Nonce, UnboundKey},
    agreement::{self, ECDH_P256, PrivateKey, UnparsedPublicKey},
    rand::SystemRandom,
    signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair},
};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use hmac::{Hmac, KeyInit, Mac};
use reqwest::{Method, StatusCode, header::CONTENT_ENCODING};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::Sha256;
use url::Url;

use crate::{
    outbound::{self, Outbound},
    time::Timestamp,
};

const KEY_LENGTH: usize = 32;
const POINT_LENGTH: usize = 65;
const AUTH_LENGTH: usize = 16;
const SALT_LENGTH: usize = 16;
/// Push services take 4096 bytes, and this is what the encryption adds.
pub const MAX_MESSAGE_BYTES: usize = 4096 - 103;
const RECORD_BYTES: u32 = 4096;
/// Push services take signatures for a day at most.
const SIGNATURE_SECONDS: i64 = 12 * 60 * 60;
const TIMEOUT: Duration = Duration::from_secs(15);
const MAX_ANSWER_BYTES: usize = 4096;

/// Where a browser gets its messages, and how to write them so that only it can read them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Subscription {
    pub endpoint: String,
    keys: Keys,
}

/// In base64url.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Keys {
    p256dh: String,
    auth: String,
}

/// With what the hub proves that it is the one to whom the browser has subscribed.
pub struct Sender {
    key: EcdsaKeyPair,
    public_key: String,
    /// Whom a push service can ask when something is wrong.
    contact: &'static str,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Delivered {
    Yes,
    /// The browser is not subscribed anymore.
    Gone,
    No(String),
}

fn hash(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("keys of any length are valid");
    for part in parts {
        mac.update(part);
    }
    mac.finalize().into_bytes().into()
}

/// The first bytes that HKDF makes of something. Nothing here needs more than one round of it.
fn derive<const LENGTH: usize>(salt: &[u8], secret: &[u8], purpose: &[&[u8]]) -> [u8; LENGTH] {
    let key = hash(salt, &[secret]);
    let parts: Vec<_> = purpose.iter().copied().chain([&[1][..]]).collect();
    let made = hash(&key, &parts);
    let mut bytes = [0; LENGTH];
    bytes.copy_from_slice(&made[..LENGTH]);
    bytes
}

fn decode<const LENGTH: usize>(text: &str) -> Option<[u8; LENGTH]> {
    // Some browsers fill up the end, and others do not.
    BASE64_URL_SAFE_NO_PAD.decode(text.trim_end_matches('=')).ok()?.try_into().ok()
}

impl Subscription {
    /// Whether somebody could write to it.
    pub fn is_valid(&self) -> bool {
        let is_address = Url::parse(&self.endpoint).is_ok_and(|url| url.scheme() == "https");
        is_address && self.reader().is_some()
    }

    fn reader(&self) -> Option<([u8; POINT_LENGTH], [u8; AUTH_LENGTH])> {
        Some((decode(&self.keys.p256dh)?, decode(&self.keys.auth)?))
    }

    fn encrypt(&self, message: &[u8]) -> Option<Vec<u8>> {
        let mut salt = [0; SALT_LENGTH];
        getrandom::fill(&mut salt).expect("the operating system provides randomness");
        self.encrypt_with(message, &PrivateKey::generate(&ECDH_P256).ok()?, salt)
    }

    /// Every message has a key of its own.
    fn encrypt_with(&self, message: &[u8], own: &PrivateKey, salt: [u8; SALT_LENGTH]) -> Option<Vec<u8>> {
        let (reader, auth) = self.reader()?;
        let own_public = own.compute_public_key().ok()?;
        let shared = agreement::agree(own, UnparsedPublicKey::new(&ECDH_P256, reader), (), |shared| Ok(shared.to_vec())).ok()?;
        let secret: [u8; 32] = derive(&auth, &shared, &[b"WebPush: info\0", &reader, own_public.as_ref()]);
        let key: [u8; 16] = derive(&salt, &secret, &[b"Content-Encoding: aes128gcm\0"]);
        let nonce: [u8; 12] = derive(&salt, &secret, &[b"Content-Encoding: nonce\0"]);
        let mut body = [message, &[2]].concat();
        let cipher = LessSafeKey::new(UnboundKey::new(&AES_128_GCM, &key).ok()?);
        cipher
            .seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::empty(), &mut body)
            .ok()?;
        let length = u8::try_from(own_public.as_ref().len()).ok()?;
        Some([&salt[..], &RECORD_BYTES.to_be_bytes(), &[length], own_public.as_ref(), &body].concat())
    }
}

impl Sender {
    /// Makes the key from the secret of the hub, so nobody has to keep another one. With another secret, browsers have to subscribe again.
    pub fn new(secret: &str, contact: &'static str) -> Self {
        let own = (0_u8..=u8::MAX).find_map(|attempt| {
            let key: [u8; KEY_LENGTH] = derive(b"hub", secret.as_bytes(), &[b"web push", &[attempt]]);
            // Almost every number is a key.
            let public_key = PrivateKey::from_private_key(&ECDH_P256, &key).ok()?.compute_public_key().ok()?;
            let pair = EcdsaKeyPair::from_private_key_and_public_key(&ECDSA_P256_SHA256_FIXED_SIGNING, &key, public_key.as_ref()).ok()?;
            Some((pair, BASE64_URL_SAFE_NO_PAD.encode(public_key.as_ref())))
        });
        let (key, public_key) = own.expect("almost every number is a key");
        Self { key, public_key, contact }
    }

    /// What browsers want to know before they subscribe.
    pub fn public_key(&self) -> &str {
        &self.public_key
    }

    fn sign(&self, audience: &str, now: Timestamp) -> String {
        let claims = json!({ "aud": audience, "exp": now.millis() / 1000 + SIGNATURE_SECONDS, "sub": self.contact });
        let [header, claims] =
            [json!({ "typ": "JWT", "alg": "ES256" }), claims].map(|part| BASE64_URL_SAFE_NO_PAD.encode(part.to_string()));
        let signed = format!("{header}.{claims}");
        let signature = self.key.sign(&SystemRandom::new(), signed.as_bytes()).expect("the key can sign");
        format!(
            "vapid t={signed}.{}, k={}",
            BASE64_URL_SAFE_NO_PAD.encode(signature.as_ref()),
            self.public_key
        )
    }

    /// Sends a message. Of several with the same topic, a browser that was away only gets the last one.
    pub async fn send(&self, outbound: &Outbound, to: &Subscription, message: &[u8], topic: &str, lifetime: Duration) -> Delivered {
        let Ok(url) = Url::parse(&to.endpoint) else {
            return Delivered::Gone;
        };
        let Some(body) = to.encrypt(message) else {
            return Delivered::Gone;
        };
        let request = outbound
            .request_guarded(Method::POST, url.clone())
            .timeout(TIMEOUT)
            .header("authorization", self.sign(&url.origin().ascii_serialization(), Timestamp::now()))
            .header(CONTENT_ENCODING, "aes128gcm")
            .header("ttl", lifetime.as_secs())
            .header("urgency", "high")
            .header("topic", topic)
            .body(body);
        match request.send().await {
            Ok(response) => {
                let status = response.status();
                drop(outbound::read_start(response, MAX_ANSWER_BYTES).await);
                match status {
                    StatusCode::NOT_FOUND | StatusCode::GONE => Delivered::Gone,
                    status if status.is_success() => Delivered::Yes,
                    status => Delivered::No(status.to_string()),
                }
            }
            Err(error) => Delivered::No(outbound::describe(error)),
        }
    }
}

#[cfg(test)]
mod tests {
    use aws_lc_rs::signature::{ECDSA_P256_SHA256_FIXED, UnparsedPublicKey as Signer};

    use super::*;

    #[test]
    fn encrypts_like_the_standard() {
        // The example in RFC 8291.
        let subscription = Subscription {
            endpoint: "https://push.example.net/push/JzLQ3raZJfFBR0aqvOMsLrt54w4rJUsV".to_owned(),
            keys: Keys {
                p256dh: "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4".to_owned(),
                auth: "BTBZMqHH6r4Tts7J_aSIgg".to_owned(),
            },
        };
        let own: [u8; KEY_LENGTH] = decode("yfWPiYE-n46HLnH0KqZOF1fJJU3MYrct3AELtAQ-oRw").unwrap();
        let own = PrivateKey::from_private_key(&ECDH_P256, &own).unwrap();
        let salt = decode("DGv6ra1nlYgDCS1FRnbzlw").unwrap();
        let encrypted = subscription
            .encrypt_with(b"When I grow up, I want to be a watermelon", &own, salt)
            .unwrap();
        assert_eq!(
            BASE64_URL_SAFE_NO_PAD.encode(encrypted),
            "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_\
             yl95bQpu6cVPTpK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN"
        );
    }

    #[test]
    fn signs_with_a_key_that_stays_the_same() {
        let sender = Sender::new("secret", "https://example.test");
        assert_eq!(sender.public_key(), Sender::new("secret", "https://example.test").public_key());
        assert_ne!(sender.public_key(), Sender::new("other", "https://example.test").public_key());
        let header = sender.sign("https://push.example.test", Timestamp::now());
        let token = header.strip_prefix("vapid t=").unwrap().split_once(',').unwrap().0;
        let (signed, signature) = token.rsplit_once('.').unwrap();
        let key: [u8; POINT_LENGTH] = decode(sender.public_key()).unwrap();
        let signature: [u8; 64] = decode(signature).unwrap();
        Signer::new(&ECDSA_P256_SHA256_FIXED, key)
            .verify(signed.as_bytes(), &signature)
            .unwrap();
    }
}
