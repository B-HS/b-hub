//! The keys of users for the services that answer questions. They are stored as the original did, so that nobody has to enter theirs again.

use std::sync::Arc;

use aes_gcm::{Aes256Gcm, KeyInit, aead::Aead};
use base64::{
    Engine,
    alphabet::STANDARD,
    engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig},
    prelude::BASE64_STANDARD,
};
use serde::Serialize;
use serde_json::Value;
use sqlx::{query, query_as};

use super::{
    Provider,
    failure::Failure,
    provider::{self, Model},
};
use crate::{
    error::AppError,
    javascript::text,
    time::Timestamp,
    trip::{
        Result, Trip, TripError,
        input::{Checked, Fields, Input},
    },
};

const KEY_LENGTH: usize = 32;
const NONCE_LENGTH: usize = 12;
const TAG_LENGTH: usize = 16;
const HINT_LENGTH: usize = 4;
/// The original does not mind whether a key ends with `=`, nor what the bits after its last byte are.
const KEY_ENCODING: GeneralPurpose = GeneralPurpose::new(
    &STANDARD,
    GeneralPurposeConfig::new()
        .with_decode_allow_trailing_bits(true)
        .with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

/// Which service somebody has a key for, and how that ends.
#[derive(Debug, Serialize)]
pub struct KeyStatus {
    provider: Provider,
    hint: String,
}

/// A key as it was submitted.
pub struct NewKey(pub String);

/// What is stored of a key.
pub struct Sealed {
    pub ciphertext: String,
    pub iv: String,
    pub tag: String,
}

/// The models that a key can use. A key that was saved again has another `iv`.
#[derive(Clone)]
pub struct KnownModels {
    iv: String,
    models: Arc<[Model]>,
}

pub struct KeyCipher(Aes256Gcm);

impl KeyCipher {
    /// Reads the setting with the key of the server. One that is wrong keeps users from asking anything, but nothing else.
    pub fn new(setting: &str) -> Option<Self> {
        let letters: String = setting
            .chars()
            .filter(|char| !char.is_whitespace())
            .map(|char| match char {
                '-' => '+',
                '_' => '/',
                char => char,
            })
            .collect();
        let key: [u8; KEY_LENGTH] = KEY_ENCODING.decode(letters).ok()?.try_into().ok()?;
        Some(Self(Aes256Gcm::new(&key.into())))
    }

    pub fn seal(&self, secret: &str) -> Sealed {
        let mut nonce = [0; NONCE_LENGTH];
        getrandom::fill(&mut nonce).expect("the operating system provides randomness");
        let mut encrypted = self
            .0
            .encrypt(&nonce.into(), secret.as_bytes())
            .expect("keys are shorter than the limit of the cipher");
        let tag = encrypted.split_off(encrypted.len() - TAG_LENGTH);
        Sealed {
            ciphertext: BASE64_STANDARD.encode(encrypted),
            iv: BASE64_STANDARD.encode(nonce),
            tag: BASE64_STANDARD.encode(tag),
        }
    }

    /// Returns nothing for a key that was changed or stored by a server with another key.
    pub fn open(&self, sealed: &Sealed) -> Option<String> {
        let nonce: [u8; NONCE_LENGTH] = BASE64_STANDARD.decode(&sealed.iv).ok()?.try_into().ok()?;
        let tag: [u8; TAG_LENGTH] = BASE64_STANDARD.decode(&sealed.tag).ok()?.try_into().ok()?;
        let encrypted = [BASE64_STANDARD.decode(&sealed.ciphertext).ok()?.as_slice(), &tag].concat();
        String::from_utf8(self.0.decrypt(&nonce.into(), encrypted.as_slice()).ok()?).ok()
    }
}

impl Input for NewKey {
    fn read(value: &Value) -> Checked<Self> {
        Fields::of(value)?.text("key", 8..=500).map(Self)
    }
}

/// The end of a key, by which its owner recognizes it.
fn hint(secret: &str) -> String {
    let start = secret
        .char_indices()
        .find(|(start, _)| text::length(&secret[*start..]) <= HINT_LENGTH);
    start.map_or_else(String::new, |(start, _)| secret[start..].to_owned())
}

impl Trip {
    fn cipher(&self) -> Result<&KeyCipher> {
        let cipher = self.assistant.cipher.as_ref();
        cipher.ok_or_else(|| TripError::worded(AppError::ServiceNotConfigured, "AI_NOT_CONFIGURED", "error.aiNotConfigured"))
    }

    /// Whether users can ask anything.
    #[allow(dead_code, reason = "the address that tells the pages about the settings is written elsewhere")]
    pub fn has_assistant(&self) -> bool {
        self.assistant.cipher.is_some()
    }

    pub async fn ai_keys(&self, user_id: &str) -> Result<Vec<KeyStatus>> {
        let keys = query_as!(
            KeyStatus,
            r#"SELECT provider AS "provider: Provider", hint FROM trip_ai_key WHERE user_id = ? ORDER BY provider"#,
            user_id
        );
        Ok(keys.fetch_all(self.database()).await?)
    }

    /// Stores a key without asking the service whether it is right.
    pub async fn save_ai_key(&self, user_id: &str, provider: Provider, NewKey(secret): &NewKey) -> Result<KeyStatus> {
        let Sealed { ciphertext, iv, tag } = self.cipher()?.seal(secret);
        let (hint, now) = (hint(secret), Timestamp::now());
        query!(
            "INSERT INTO trip_ai_key (user_id, provider, ciphertext, iv, tag, hint, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)
             ON DUPLICATE KEY UPDATE ciphertext = VALUES(ciphertext), iv = VALUES(iv), tag = VALUES(tag), hint = VALUES(hint),
                                     updated_at = VALUES(updated_at)",
            user_id,
            provider,
            ciphertext,
            iv,
            tag,
            hint,
            now,
            now
        )
        .execute(self.database())
        .await?;
        Ok(KeyStatus { provider, hint })
    }

    /// Removes a key. One that is not there is as good as removed.
    pub async fn remove_ai_key(&self, user_id: &str, provider: Provider) -> Result<()> {
        query!("DELETE FROM trip_ai_key WHERE user_id = ? AND provider = ?", user_id, provider)
            .execute(self.database())
            .await?;
        self.assistant.models.invalidate(&(user_id.to_owned(), provider));
        Ok(())
    }

    async fn sealed_key(&self, user_id: &str, provider: Provider) -> Result<Sealed> {
        let key = query_as!(
            Sealed,
            "SELECT ciphertext, iv, tag FROM trip_ai_key WHERE user_id = ? AND provider = ?",
            user_id,
            provider
        );
        let key = key.fetch_optional(self.database()).await?;
        key.ok_or_else(|| Failure::KeyRequired.into())
    }

    fn open_key(&self, sealed: &Sealed) -> Result<String> {
        let secret = self.cipher()?.open(sealed);
        secret.ok_or_else(|| AppError::InternalError("a stored key for an AI service cannot be read".into()).into())
    }

    /// The key itself, which is only for the service that it belongs to.
    pub(super) async fn ai_key(&self, user_id: &str, provider: Provider) -> Result<String> {
        self.open_key(&self.sealed_key(user_id, provider).await?)
    }

    /// The models that the stored key can use. They are remembered for a while.
    pub async fn ai_models(&self, user_id: &str, provider: Provider, is_refresh: bool) -> Result<Arc<[Model]>> {
        let sealed = self.sealed_key(user_id, provider).await?;
        let place = (user_id.to_owned(), provider);
        let known = self
            .assistant
            .models
            .get(&place)
            .filter(|known| !is_refresh && known.iv == sealed.iv);
        if let Some(known) = known {
            return Ok(known.models);
        }
        let models: Arc<[Model]> = provider::models(&self.services.outbound, provider, &self.open_key(&sealed)?)
            .await?
            .into();
        let known = KnownModels {
            iv: sealed.iv,
            models: models.clone(),
        };
        self.assistant.models.insert(place, known);
        Ok(models)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::golden;

    const SECRET: &str = "sk-local-옮기기-1234";

    fn cipher() -> KeyCipher {
        KeyCipher::new(&BASE64_STANDARD.encode([7; KEY_LENGTH])).unwrap()
    }

    fn sealed_by_the_original() -> Sealed {
        Sealed {
            ciphertext: "+N04mzyB4ldKtl+j9mJNOzMBduIUnYM=".to_owned(),
            iv: "1qW9MnlCi6ERyxSA".to_owned(),
            tag: "TWNDMwuwFCbeX2eFIhYszw==".to_owned(),
        }
    }

    #[test]
    fn opens_what_the_original_stored() {
        assert_eq!(cipher().open(&sealed_by_the_original()).unwrap(), SECRET);
    }

    #[test]
    fn opens_what_it_stored_unless_that_was_changed() {
        let sealed = cipher().seal(SECRET);
        assert_ne!(sealed.iv, cipher().seal(SECRET).iv);
        assert_eq!(cipher().open(&sealed).unwrap(), SECRET);
        let other_tag = BASE64_STANDARD.encode([0; TAG_LENGTH]);
        assert_eq!(cipher().open(&Sealed { tag: other_tag, ..sealed }), None);
        let other = KeyCipher::new(&BASE64_STANDARD.encode([8; KEY_LENGTH])).unwrap();
        assert_eq!(other.open(&sealed_by_the_original()), None);
    }

    #[test]
    fn takes_the_same_settings_as_the_original() {
        for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/trip/ai-encryption-key.json")) {
            assert_eq!(KeyCipher::new(input.as_str().unwrap()).is_some(), output, "{input}");
        }
    }

    #[test]
    fn shows_the_end_of_a_key() {
        for (secret, expected) in [
            ("sk-test-1234", "1234"),
            ("123", "123"),
            ("키가나다라", "가나다라"),
            ("ab\u{1F600}cde", "cde"),
        ] {
            assert_eq!(hint(secret), expected);
        }
    }
}
