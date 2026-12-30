//! The keys of users for the services that answer questions, which the hub stores for all applications. Those that this one has stored
//! itself before are handed over.

use std::sync::Arc;

use base64::{
    Engine,
    alphabet::STANDARD,
    engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig},
    prelude::BASE64_STANDARD,
};
use serde::Serialize;
use serde_json::Value;
use sqlx::query;

use super::{
    Assistant, Provider,
    failure::Failure,
    provider::{self, Model},
};
use crate::{
    ai::{FormerKey, StoredKey},
    cipher::{self, Key, TAG_LENGTH},
    error::AppError,
    time::Timestamp,
    trip::{
        Result, Trip, TripError,
        input::{Checked, Fields, Input},
    },
};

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

/// The models that a key can use. A key that was saved again is encrypted differently.
#[derive(Clone)]
pub struct KnownModels {
    encrypted: String,
    models: Arc<[Model]>,
}

/// Reads the keys that were stored here.
pub struct KeyCipher(Key);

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
        let key = KEY_ENCODING.decode(letters).ok()?.try_into().ok()?;
        Some(Self(key))
    }

    /// Returns nothing for a key that was changed or stored by a server with another key.
    pub fn open(&self, sealed: &Sealed) -> Option<String> {
        let nonce = BASE64_STANDARD.decode(&sealed.iv).ok()?.try_into().ok()?;
        let tag: [u8; TAG_LENGTH] = BASE64_STANDARD.decode(&sealed.tag).ok()?.try_into().ok()?;
        let encrypted = [BASE64_STANDARD.decode(&sealed.ciphertext).ok()?.as_slice(), &tag].concat();
        String::from_utf8(cipher::open(&self.0, &nonce, &encrypted, &[])?).ok()
    }
}

impl Input for NewKey {
    fn read(value: &Value) -> Checked<Self> {
        Fields::of(value)?.text("key", 8..=500).map(Self)
    }
}

impl Trip {
    fn require_assistant(&self) -> Result<()> {
        if self.has_assistant() {
            Ok(())
        } else {
            Err(TripError::worded(
                AppError::ServiceNotConfigured,
                "AI_NOT_CONFIGURED",
                "error.aiNotConfigured",
            ))
        }
    }

    /// Whether users can ask anything.
    pub fn has_assistant(&self) -> bool {
        self.services.ai_keys.is_configured()
    }

    pub async fn ai_keys(&self, user_id: &str) -> Result<Vec<KeyStatus>> {
        let keys = self.services.ai_keys.list(user_id).await?;
        let keys = keys.into_iter().filter_map(|key| {
            Some(KeyStatus {
                provider: Provider::of(key.provider)?,
                hint: key.hint,
            })
        });
        Ok(keys.collect())
    }

    /// Stores a key for all applications, unless the service refuses it. Otherwise a wrong one would take the place of one that works.
    pub async fn save_ai_key(&self, user_id: &str, provider: Provider, NewKey(secret): &NewKey) -> Result<KeyStatus> {
        self.require_assistant()?;
        provider::models(&self.services.outbound, provider, secret).await?;
        self.services.ai_keys.store(user_id, provider.into(), secret, None).await?;
        let key = self.stored_key(user_id, provider).await?;
        Ok(KeyStatus { provider, hint: key.hint })
    }

    /// Removes a key from all applications. One that is not there is as good as removed.
    pub async fn remove_ai_key(&self, user_id: &str, provider: Provider) -> Result<()> {
        self.services.ai_keys.forget(user_id, provider.into()).await?;
        self.assistant.models.invalidate(&(user_id.to_owned(), provider));
        Ok(())
    }

    async fn stored_key(&self, user_id: &str, provider: Provider) -> Result<StoredKey> {
        self.require_assistant()?;
        let key = self.services.ai_keys.find(user_id, provider.into()).await?;
        key.ok_or_else(|| Failure::KeyRequired.into())
    }

    async fn open_key(&self, key: &StoredKey) -> Result<String> {
        let secret = self.services.ai_keys.open(key).await;
        secret.map_err(|_| AppError::InternalError("a stored key for an AI service cannot be read".into()).into())
    }

    /// The key itself, which is only for the service that it belongs to.
    pub(super) async fn ai_key(&self, user_id: &str, provider: Provider) -> Result<String> {
        self.open_key(&self.stored_key(user_id, provider).await?).await
    }

    /// The models that the stored key can use. They are remembered for a while.
    pub async fn ai_models(&self, user_id: &str, provider: Provider, is_refresh: bool) -> Result<Arc<[Model]>> {
        let key = self.stored_key(user_id, provider).await?;
        let place = (user_id.to_owned(), provider);
        let known = self
            .assistant
            .models
            .get(&place)
            .filter(|known| !is_refresh && known.encrypted == key.encrypted);
        if let Some(known) = known {
            return Ok(known.models);
        }
        let models: Arc<[Model]> = provider::models(&self.services.outbound, provider, &self.open_key(&key).await?)
            .await?
            .into();
        let known = KnownModels {
            encrypted: key.encrypted,
            models: models.clone(),
        };
        self.assistant.models.insert(place, known);
        Ok(models)
    }

    /// Hands the keys that were stored here over to the hub. Their rows stay, but none is handed over twice, so that one that its owner
    /// removes afterwards does not come back.
    pub async fn hand_over_ai_keys(&self) -> Result<(), AppError> {
        let Assistant { former: Some(cipher), .. } = &*self.assistant else {
            return Ok(());
        };
        if !self.has_assistant() {
            return Ok(());
        }
        let rows = query!(
            r#"SELECT user_id, provider AS "provider: Provider", ciphertext, iv, tag, created_at AS "created_at: Timestamp"
               FROM trip_ai_key WHERE moved_at IS NULL"#
        );
        for row in rows.fetch_all(self.database()).await? {
            let sealed = Sealed {
                ciphertext: row.ciphertext,
                iv: row.iv,
                tag: row.tag,
            };
            let Some(key) = cipher.open(&sealed) else {
                tracing::warn!(
                    provider = <&str>::from(row.provider),
                    "a key of trip for an AI service cannot be read"
                );
                continue;
            };
            let former = FormerKey {
                user_id: row.user_id,
                provider: row.provider.into(),
                key,
                created_at: row.created_at,
            };
            self.services.ai_keys.adopt(&former).await?;
            query!(
                "UPDATE trip_ai_key SET moved_at = ? WHERE user_id = ? AND provider = ?",
                Timestamp::now(),
                former.user_id,
                row.provider
            )
            .execute(self.database())
            .await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{cipher::KEY_LENGTH, golden};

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
    fn opens_nothing_that_was_changed_or_stored_by_another_server() {
        let changed = Sealed {
            tag: BASE64_STANDARD.encode([0; TAG_LENGTH]),
            ..sealed_by_the_original()
        };
        assert_eq!(cipher().open(&changed), None);
        let other = KeyCipher::new(&BASE64_STANDARD.encode([8; KEY_LENGTH])).unwrap();
        assert_eq!(other.open(&sealed_by_the_original()), None);
    }

    #[test]
    fn takes_the_same_settings_as_the_original() {
        for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/trip/ai-encryption-key.json")) {
            assert_eq!(KeyCipher::new(input.as_str().unwrap()).is_some(), output, "{input}");
        }
    }
}
