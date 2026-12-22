use std::sync::Arc;

use aes_gcm::{Aes256Gcm, KeyInit, aead::Aead};
use base64::{Engine, prelude::BASE64_STANDARD};
use moka::future::Cache;
use scrypt::Params;

const VERSION_PREFIX: &str = "v2:";
const SALT_LENGTH: usize = 16;
const NONCE_LENGTH: usize = 12;
const TAG_LENGTH: usize = 16;
const KEY_LENGTH: usize = 32;
const MAX_CACHED_KEYS: u64 = 500;

type Key = [u8; KEY_LENGTH];

#[derive(Debug, thiserror::Error)]
pub enum CipherError {
    #[error("the encrypted text is damaged or was encrypted with another secret")]
    Unreadable,
}

/// Encrypts the credentials of other services before they are stored.
///
/// Every text has its own salt, and turning the secret into a key is slow on purpose, so keys are remembered.
#[derive(Clone)]
pub struct Cipher {
    secret: Arc<str>,
    keys: Cache<[u8; SALT_LENGTH], Key>,
}

impl Cipher {
    pub fn new(secret: &str) -> Self {
        Self {
            secret: secret.into(),
            keys: Cache::new(MAX_CACHED_KEYS),
        }
    }

    pub async fn encrypt(&self, text: &str) -> String {
        let mut salt = [0; SALT_LENGTH];
        let mut nonce = [0; NONCE_LENGTH];
        getrandom::fill(&mut salt).expect("the operating system provides randomness");
        getrandom::fill(&mut nonce).expect("the operating system provides randomness");
        let mut encrypted = aes(&self.key(salt).await)
            .encrypt(&nonce.into(), text.as_bytes())
            .expect("credentials are shorter than the limit of the cipher");
        let tag = encrypted.split_off(encrypted.len() - TAG_LENGTH);
        let payload = [&salt[..], &nonce, &tag, &encrypted].concat();
        format!("{VERSION_PREFIX}{}", BASE64_STANDARD.encode(payload))
    }

    pub async fn decrypt(&self, text: &str) -> Result<String, CipherError> {
        let (key, payload) = match text.strip_prefix(VERSION_PREFIX) {
            Some(encoded) => {
                let payload = decode(encoded)?;
                let (salt, payload) = payload.split_first_chunk().ok_or(CipherError::Unreadable)?;
                (self.key(*salt).await, payload.to_vec())
            }
            None => (self.first_version_key(), decode(text)?),
        };
        let (nonce, rest) = payload.split_first_chunk::<NONCE_LENGTH>().ok_or(CipherError::Unreadable)?;
        let (tag, encrypted) = rest.split_at_checked(TAG_LENGTH).ok_or(CipherError::Unreadable)?;
        let decrypted = aes(&key)
            .decrypt(&(*nonce).into(), [encrypted, tag].concat().as_slice())
            .map_err(|_| CipherError::Unreadable)?;
        String::from_utf8(decrypted).map_err(|_| CipherError::Unreadable)
    }

    async fn key(&self, salt: [u8; SALT_LENGTH]) -> Key {
        let secret = self.secret.clone();
        let derive = async move {
            tokio::task::spawn_blocking(move || {
                let mut key = [0; KEY_LENGTH];
                let cost = Params::new(14, 8, 1).expect("the cost is valid");
                scrypt::scrypt(secret.as_bytes(), &salt, &cost, &mut key).expect("the length is valid");
                key
            })
            .await
            .expect("deriving a key does not panic")
        };
        self.keys.get_with(salt, derive).await
    }

    /// The first texts were encrypted with the secret itself, cut or filled up to the length of a key.
    fn first_version_key(&self) -> Key {
        let mut key = [b'0'; KEY_LENGTH];
        for (byte, secret) in key.iter_mut().zip(self.secret.bytes()) {
            *byte = secret;
        }
        key
    }
}

fn aes(key: &Key) -> Aes256Gcm {
    Aes256Gcm::new(&(*key).into())
}

fn decode(text: &str) -> Result<Vec<u8>, CipherError> {
    BASE64_STANDARD.decode(text).map_err(|_| CipherError::Unreadable)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "compare-only-secret-0123456789-abcdef";
    const FIRST_VERSION: &str = "qQ/iXF8avQGF4E0zmbjZW06xbaAKhYtdra0wdiusX55Ig4WXnQA4VsnPI5Z9MHQ=";
    const SECOND_VERSION: &str = "v2:cWSC1o8VT4H0M0DffTL9fY7dvszIClYoqYfop3TgMBzcuRP3ft6cEtCkaoVA3x9YbENzyjVi9QEQO+iR8zns";

    #[tokio::test]
    async fn reads_what_the_original_server_wrote() {
        let cipher = Cipher::new(SECRET);
        for text in [FIRST_VERSION, SECOND_VERSION] {
            assert_eq!(cipher.decrypt(text).await.unwrap(), r#"{"apiKey":"비밀"}"#);
        }
    }

    #[tokio::test]
    async fn reads_what_it_wrote() {
        let cipher = Cipher::new(SECRET);
        let encrypted = cipher.encrypt("비밀").await;
        assert_ne!(encrypted, cipher.encrypt("비밀").await);
        assert_eq!(cipher.decrypt(&encrypted).await.unwrap(), "비밀");
        assert!(Cipher::new("other").decrypt(&encrypted).await.is_err());
    }

    #[tokio::test]
    async fn refuses_damaged_texts() {
        let cipher = Cipher::new(SECRET);
        for text in ["", "v2:", "v2:AAAA", "not base64!", "AAAA"] {
            assert!(cipher.decrypt(text).await.is_err(), "{text}");
        }
    }
}
