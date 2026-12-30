//! The keys that users have for the services that answer questions. There is one for each service and user, whichever application it was
//! entered in.

use std::sync::Arc;

use futures_util::TryStreamExt;
use serde::{Serialize, de::DeserializeOwned};
use sqlx::MySqlPool;

use super::{
    ProviderName,
    connection::{API_KEY, ApiKey, ConnectionStatus},
};
use crate::{
    cipher::Cipher,
    error::{AppError, Result, retry_locked},
    time::Timestamp,
};

const HINT_CHARS: usize = 4;

/// Stores keys and reads them again. Applications borrow this, so that none of them needs a key of its own.
#[derive(Clone)]
pub struct Keys {
    database: MySqlPool,
    /// Missing when no secret is configured, in which case nothing can be stored.
    cipher: Option<Arc<Cipher>>,
}

/// A key that its owner has not switched off, still encrypted.
#[derive(Clone, Debug)]
pub struct StoredKey {
    id: i32,
    pub provider: ProviderName,
    /// The end of the key, by which its owner recognizes it.
    pub hint: String,
    /// Whether the service has refused the key since it was stored.
    pub is_refused: bool,
    /// What else the service said against it.
    pub complaint: Option<String>,
    /// When the service accepted it last.
    pub checked_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub encrypted: String,
}

/// What a service said to a key.
#[derive(Clone, Copy, Debug)]
pub enum Verdict<'a> {
    /// It knows the key, though it may have said something against it.
    Accepted(Option<&'a str>),
    /// Something else was in the way.
    Failed(&'a str),
    Refused(&'a str),
}

/// A key that an application has kept for itself before.
pub struct FormerKey {
    pub user_id: String,
    pub provider: ProviderName,
    pub key: String,
    pub created_at: Timestamp,
}

/// The end of a key.
pub(super) fn hint(key: &str) -> String {
    let start = key.char_indices().rev().nth(HINT_CHARS - 1).map_or(0, |(start, _)| start);
    key[start..].to_owned()
}

impl Keys {
    pub fn new(database: MySqlPool, secret: Option<&str>) -> Self {
        Self {
            database,
            cipher: secret.map(|secret| Arc::new(Cipher::new(secret))),
        }
    }

    /// The same keys with other connections, such as those of an application.
    pub fn with_database(&self, database: MySqlPool) -> Self {
        Self {
            database,
            cipher: self.cipher.clone(),
        }
    }

    /// Whether anything can be stored.
    pub fn is_configured(&self) -> bool {
        self.cipher.is_some()
    }

    fn cipher(&self) -> Result<&Cipher> {
        self.cipher.as_deref().ok_or(AppError::ServiceNotConfigured)
    }

    pub(super) async fn encrypt(&self, credentials: &impl Serialize) -> Result<String> {
        Ok(self.cipher()?.encrypt(&serde_json::to_string(credentials)?).await)
    }

    pub(super) async fn decrypt<T: DeserializeOwned>(&self, encrypted: &str) -> Result<T> {
        let invalid = |error: &dyn std::error::Error| AppError::AiCredentialsInvalid(error.to_string());
        let text = self.cipher()?.decrypt(encrypted).await.map_err(|error| invalid(&error))?;
        serde_json::from_str(&text).map_err(|error| invalid(&error))
    }

    /// The keys of a user in the order of the names of their services. Logins and what was switched off are left out.
    pub async fn list(&self, user_id: &str) -> sqlx::Result<Vec<StoredKey>> {
        let rows = sqlx::query!(
            r#"SELECT id, provider, key_hint, status, status_detail, checked_at AS "checked_at: Timestamp",
                      created_at AS "created_at: Timestamp", credentials
               FROM ai_providers WHERE user_id = ? AND auth_type = ? AND status <> ? ORDER BY provider"#,
            user_id,
            API_KEY,
            ConnectionStatus::Disabled.name()
        );
        let rows = rows.fetch_all(&self.database).await?;
        let keys = rows.into_iter().filter_map(|row| {
            let is_refused = row.status == ConnectionStatus::ReauthRequired.name();
            Some(StoredKey {
                id: row.id,
                provider: row.provider.parse().ok()?,
                hint: row.key_hint.unwrap_or_default(),
                is_refused,
                complaint: row.status_detail.filter(|_| !is_refused),
                checked_at: row.checked_at,
                created_at: row.created_at,
                encrypted: row.credentials,
            })
        });
        Ok(keys.collect())
    }

    pub async fn find(&self, user_id: &str, provider: ProviderName) -> sqlx::Result<Option<StoredKey>> {
        let keys = self.list(user_id).await?;
        Ok(keys.into_iter().find(|key| key.provider == provider))
    }

    /// Reads a key for sending it to its service.
    pub async fn open(&self, key: &StoredKey) -> Result<String> {
        let ApiKey { api_key } = self.decrypt(&key.encrypted).await?;
        Ok(api_key)
    }

    /// Stores a key that its service has just accepted, in place of an older one. Its models are fetched when somebody asks for them.
    pub async fn store(&self, user_id: &str, provider: ProviderName, key: &str, complaint: Option<&str>) -> Result<()> {
        let encrypted = self.encrypt(&ApiKey { api_key: key.to_owned() }).await?;
        let (hint, now) = (hint(key), Timestamp::now());
        let store = async || {
            sqlx::query!(
                "INSERT INTO ai_providers (user_id, provider, auth_type, credentials, key_hint, status_detail, checked_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?) AS new
                 ON DUPLICATE KEY UPDATE auth_type = new.auth_type, credentials = new.credentials, key_hint = new.key_hint,
                    status = 'active', status_detail = new.status_detail, checked_at = new.checked_at, models_fetched_at = NULL,
                    updated_at = ?",
                user_id,
                provider.as_str(),
                API_KEY,
                encrypted,
                hint,
                complaint,
                now,
                now
            )
            .execute(&self.database)
            .await
        };
        retry_locked(store).await?;
        Ok(())
    }

    /// Notes what a service said, unless the owner has stored another key in the meantime.
    pub async fn note(&self, key: &StoredKey, verdict: Verdict<'_>) -> sqlx::Result<()> {
        let now = Timestamp::now();
        let active = ConnectionStatus::Active;
        // A failure says nothing about a key that was refused before.
        let (status, detail, checked_at, passed_over) = match verdict {
            Verdict::Accepted(detail) => (active, detail, Some(now), ConnectionStatus::Disabled),
            Verdict::Failed(detail) => (active, Some(detail), None, ConnectionStatus::ReauthRequired),
            Verdict::Refused(detail) => (ConnectionStatus::ReauthRequired, Some(detail), None, ConnectionStatus::Disabled),
        };
        sqlx::query!(
            "UPDATE ai_providers SET status = ?, status_detail = ?, checked_at = COALESCE(?, checked_at), updated_at = ?
             WHERE id = ? AND credentials = ? AND status NOT IN (?, ?)",
            status.name(),
            detail,
            checked_at,
            now,
            key.id,
            key.encrypted,
            ConnectionStatus::Disabled.name(),
            passed_over.name()
        )
        .execute(&self.database)
        .await?;
        Ok(())
    }

    /// Takes a key away from every application. Returns whether there was one.
    pub async fn forget(&self, user_id: &str, provider: ProviderName) -> sqlx::Result<bool> {
        let delete = sqlx::query!(
            "DELETE FROM ai_providers WHERE user_id = ? AND provider = ? AND auth_type = ?",
            user_id,
            provider.as_str(),
            API_KEY
        );
        Ok(delete.execute(&self.database).await?.rows_affected() > 0)
    }

    /// Takes over a key that an application has kept for itself, unless the user already has one for the same service.
    pub async fn adopt(&self, former: &FormerKey) -> Result<()> {
        let encrypted = self
            .encrypt(&ApiKey {
                api_key: former.key.clone(),
            })
            .await?;
        sqlx::query!(
            "INSERT INTO ai_providers (user_id, provider, auth_type, credentials, key_hint, created_at) VALUES (?, ?, ?, ?, ?, ?)
             ON DUPLICATE KEY UPDATE user_id = ai_providers.user_id",
            former.user_id,
            former.provider.as_str(),
            API_KEY,
            encrypted,
            hint(&former.key),
            former.created_at
        )
        .execute(&self.database)
        .await?;
        Ok(())
    }

    /// Notes the ends of keys that were stored before anybody did.
    pub async fn add_hints(&self) -> Result<()> {
        let rows = sqlx::query!(
            "SELECT id, credentials FROM ai_providers WHERE auth_type = ? AND key_hint IS NULL",
            API_KEY
        );
        let rows: Vec<_> = rows.fetch(&self.database).try_collect().await?;
        for row in rows {
            // One that cannot be read is of no use to its owner either, who finds out when it is used.
            let Ok(ApiKey { api_key }) = self.decrypt(&row.credentials).await else {
                continue;
            };
            sqlx::query!(
                "UPDATE ai_providers SET key_hint = ? WHERE id = ? AND credentials = ?",
                hint(&api_key),
                row.id,
                row.credentials
            )
            .execute(&self.database)
            .await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_the_end_of_a_key() {
        for (key, expected) in [("sk-test-1234", "1234"), ("123", "123"), ("키가나다라", "가나다라"), ("", "")] {
            assert_eq!(hint(key), expected);
        }
    }
}
