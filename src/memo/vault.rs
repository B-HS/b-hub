//! The keys of locked pages. A password that only the user knows opens them, on their own devices. The hub stores what it cannot read.

use base64::{Engine, prelude::BASE64_STANDARD};
use chrono::TimeDelta;
use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::{MySqlConnection, types::Json};
use uuid::Uuid;

use super::{
    Memo,
    space::{Choice, Space},
};
use crate::{
    error::{AppError, Result},
    extract::Reason,
    time::Timestamp,
};

/// The vector, a key of 32 bytes and the tag, as AES-256-GCM writes them.
const WRAPPED_BYTES: usize = 12 + 32 + 16;
/// Fewer make it too easy to try many passwords.
const MIN_ITERATIONS: u32 = 600_000;
const MAX_ITERATIONS: u32 = 20_000_000;
const MIN_SALT_BYTES: usize = 16;
const MAX_SALT_BYTES: usize = 64;
const MAX_HINT_CHARS: usize = 200;
/// Whoever resets the vault has to have signed in this shortly before.
const FRESH: TimeDelta = TimeDelta::minutes(10);

/// How a password becomes the key that wraps the others. Devices do that, and the hub only keeps it for them.
#[derive(Clone, Debug, Serialize, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct Derivation {
    algorithm: Algorithm,
    #[garde(range(min = MIN_ITERATIONS, max = MAX_ITERATIONS))]
    iterations: u32,
    /// In base64.
    #[garde(custom(is_salt))]
    salt: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
enum Algorithm {
    #[serde(rename = "PBKDF2-SHA256")]
    Pbkdf2Sha256,
}

/// A key that another key has encrypted, in base64.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct WrappedKey(String);

/// What a user begins with, and gets again after a reset.
#[derive(Clone, Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct NewVault {
    #[serde(default = "Uuid::new_v4")]
    id: Uuid,
    #[garde(dive)]
    derivation: Derivation,
    wrapped_key: WrappedKey,
    /// The same key, wrapped with what the user has written down.
    recovery_key: WrappedKey,
    #[garde(inner(length(chars, min = 1, max = MAX_HINT_CHARS)))]
    #[serde(default)]
    hint: Option<String>,
}

/// Another password for the same key, so that no page has to be encrypted again.
#[derive(Clone, Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct NewPassword {
    /// What the client has read. Two devices must not take the password away from each other.
    revision: u32,
    #[garde(dive)]
    derivation: Derivation,
    wrapped_key: WrappedKey,
    /// Stays as it is when it is missing.
    #[serde(default)]
    recovery_key: Option<WrappedKey>,
    #[garde(inner(length(chars, min = 1, max = MAX_HINT_CHARS)))]
    #[serde(default)]
    hint: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultKey {
    id: String,
    derivation: Json<Derivation>,
    wrapped_key: String,
    recovery_key: String,
    hint: Option<String>,
    revision: u32,
    /// Whether pages are locked with it from now on. The others only open what was locked before a reset.
    is_current: bool,
    /// How many pages it opens.
    page_count: i64,
    created_at: Timestamp,
}

/// All keys of a user, with the current one first. There is none before the user locks something.
#[derive(Debug, Serialize)]
pub struct Vault {
    keys: Vec<VaultKey>,
}

fn is_salt(salt: &str, (): &()) -> garde::Result {
    match BASE64_STANDARD.decode(salt) {
        Ok(bytes) if (MIN_SALT_BYTES..=MAX_SALT_BYTES).contains(&bytes.len()) => Ok(()),
        _ => Err(Reason::InvalidFormat.into()),
    }
}

impl TryFrom<String> for WrappedKey {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        match BASE64_STANDARD.decode(&text) {
            Ok(bytes) if bytes.len() == WRAPPED_BYTES => Ok(Self(text)),
            _ => Err("not a key that AES-256-GCM has wrapped"),
        }
    }
}

/// Refuses a key that pages cannot be locked with, because it is not the current one of the user.
pub(super) async fn check_current(connection: &mut MySqlConnection, user_id: &str, key_id: Uuid) -> Result<()> {
    let key = sqlx::query_scalar!(
        "SELECT id FROM memo_key WHERE id = ? AND user_id = ? AND retired_at IS NULL FOR SHARE",
        key_id.to_string(),
        user_id
    );
    if key.fetch_optional(connection).await?.is_some() {
        Ok(())
    } else {
        Err(AppError::MemoVaultNotFound)
    }
}

impl Memo {
    pub async fn vault(&self, user_id: &str) -> Result<Vault> {
        let space = self.space(user_id).await?;
        let keys = sqlx::query_as!(
            VaultKey,
            r#"SELECT id AS "id!", derivation AS "derivation!: Json<Derivation>", wrapped_key AS "wrapped_key!", recovery_key AS "recovery_key!",
                      hint, revision AS "revision!", retired_at IS NULL AS "is_current!: bool", created_at AS "created_at!",
                      (SELECT COUNT(*) FROM memo_page WHERE space_id = ? AND encryption->>'$.keyId' = memo_key.id) AS "page_count!"
               FROM memo_key WHERE user_id = ? ORDER BY retired_at IS NULL DESC, retired_at DESC, id"#,
            space.id,
            user_id
        );
        let mut keys = keys.fetch_all(&self.database).await?;
        // A key that opens nothing would only make the user look for an old password.
        keys.retain(|key| key.is_current || key.page_count > 0);
        Ok(Vault { keys })
    }

    pub async fn create_vault(&self, user_id: &str, new: &NewVault) -> Result<Vault> {
        self.set_vault(user_id, new, false).await
    }

    /// Begins with another key, for whoever has forgotten the password. What is locked already still needs the old one.
    pub async fn reset_vault(&self, user_id: &str, new: &NewVault, signed_in_at: Timestamp) -> Result<Vault> {
        if Timestamp::now() - signed_in_at >= FRESH {
            return Err(AppError::MemoSignInAgain);
        }
        self.set_vault(user_id, new, true).await
    }

    async fn set_vault(&self, user_id: &str, new: &NewVault, is_reset: bool) -> Result<Vault> {
        self.space(user_id).await?;
        let mut transaction = self.database.begin().await?;
        let mut space = Space::lock(&mut transaction, user_id).await?;
        let id = new.id.to_string();
        let known = sqlx::query!(
            r#"SELECT user_id = ? AS "is_own!: bool" FROM memo_key WHERE id = ? FOR UPDATE"#,
            user_id,
            id
        );
        match known.fetch_optional(&mut *transaction).await? {
            // The same request again.
            Some(known) if known.is_own => {
                drop(transaction);
                return self.vault(user_id).await;
            }
            Some(_) => return Err(AppError::MemoIdTaken),
            None => {}
        }
        let now = Timestamp::now();
        let retired = sqlx::query!(
            "UPDATE memo_key SET retired_at = ? WHERE user_id = ? AND retired_at IS NULL",
            now,
            user_id
        );
        let has_vault = retired.execute(&mut *transaction).await?.rows_affected() > 0;
        if has_vault && !is_reset {
            return Err(AppError::MemoVaultExists);
        }
        // What opened nothing opens nothing later either, because nothing is locked with it anymore.
        sqlx::query!(
            "DELETE FROM memo_key WHERE user_id = ? AND NOT EXISTS (
                 SELECT 1 FROM memo_page WHERE space_id = ? AND encryption->>'$.keyId' = memo_key.id
             )",
            user_id,
            space.id
        )
        .execute(&mut *transaction)
        .await?;
        sqlx::query!(
            "INSERT INTO memo_key (id, user_id, derivation, wrapped_key, recovery_key, hint) VALUES (?, ?, ?, ?, ?, ?)",
            id,
            user_id,
            Json(&new.derivation),
            new.wrapped_key.0,
            new.recovery_key.0,
            new.hint
        )
        .execute(&mut *transaction)
        .await?;
        space.record_choice(&mut transaction, Choice::Settings).await?;
        space.save(&mut transaction).await?;
        transaction.commit().await?;
        self.live.changed(user_id, space.seq);
        self.vault(user_id).await
    }

    pub async fn change_password(&self, user_id: &str, new: &NewPassword) -> Result<Vault> {
        self.space(user_id).await?;
        let mut transaction = self.database.begin().await?;
        let mut space = Space::lock(&mut transaction, user_id).await?;
        let key = sqlx::query!(
            "SELECT id, revision FROM memo_key WHERE user_id = ? AND retired_at IS NULL FOR UPDATE",
            user_id
        );
        let key = key.fetch_optional(&mut *transaction).await?.ok_or(AppError::MemoVaultNotFound)?;
        if key.revision != new.revision {
            return Err(AppError::MemoConflict);
        }
        sqlx::query!(
            "UPDATE memo_key SET derivation = ?, wrapped_key = ?, recovery_key = COALESCE(?, recovery_key), hint = ?, revision = revision + 1,
                                 updated_at = ? WHERE id = ?",
            Json(&new.derivation),
            new.wrapped_key.0,
            new.recovery_key.as_ref().map(|key| &key.0),
            new.hint,
            Timestamp::now(),
            key.id
        )
        .execute(&mut *transaction)
        .await?;
        space.record_choice(&mut transaction, Choice::Settings).await?;
        space.save(&mut transaction).await?;
        transaction.commit().await?;
        self.live.changed(user_id, space.seq);
        self.vault(user_id).await
    }
}
