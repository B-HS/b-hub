//! The keys that players store for the AI services. Nobody ever sees one again, not even its owner.

use serde::Serialize;
use sqlx::{Error, MySqlConnection};

use super::{
    Ai,
    provider::{Failure, FailureKind, Model, Provider},
    secret_box::{Binding, Opened, Sealed, SecretBox, Unreadable, Wrapped},
};
use crate::{
    error::error_number,
    rbms::error::{Code, RbmsError, Result},
    time::Timestamp,
};

/// What talking to a service about a key is called in the list of the work that is not finished.
const TASK: &str = "rbms ai key";
/// How much of the end of a key its owner still sees.
const HINT_LENGTH: usize = 4;
const NOT_FOUND: &str = "credential_not_found";
const UNREADABLE: &str = "credential_undecryptable";
const UNKNOWN_SERVER_KEY: &str = "ai_credential_kek_unknown";
const NOT_STORED: &str = "ai_credential_write_failed";

/// What the pages show of a key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Credential {
    pub provider: Provider,
    pub key_hint: String,
    /// The model that answers, once one was chosen.
    pub model: Option<String>,
    pub created_at: i64,
    pub last_validated_at: Option<i64>,
    /// What the service said against the key the last time that it was used.
    pub last_error_kind: Option<FailureKind>,
}

struct CredentialRow {
    provider: String,
    key_hint: String,
    model: Option<String>,
    created_at: Timestamp,
    last_validated_at: Option<i64>,
    last_error_kind: Option<String>,
}

impl CredentialRow {
    /// Leaves out the keys for services that this server does not know.
    fn into_credential(self) -> Option<Credential> {
        Some(Credential {
            provider: self.provider.parse().ok()?,
            key_hint: self.key_hint,
            model: self.model,
            created_at: self.created_at.millis(),
            last_validated_at: self.last_validated_at,
            last_error_kind: self.last_error_kind.and_then(|kind| kind.parse().ok()),
        })
    }
}

/// A key that is refused somewhere may still be the right one. Its owner is only warned.
fn is_authenticated(failure: Option<&Failure>) -> bool {
    failure.is_none_or(|failure| failure.kind == FailureKind::Forbidden)
}

/// Leaves out what was to be stored, which is the key, even though it is encrypted.
fn not_stored(error: &Error) -> RbmsError {
    let number = error_number(error).unwrap_or_default();
    RbmsError::internal(format!("a key for an AI service could not be stored because of error {number}")).with_reason(NOT_STORED)
}

pub fn not_found() -> RbmsError {
    RbmsError::from(Code::AiCredentialNotFound).with_reason(NOT_FOUND)
}

/// Takes all keys out of an account that somebody else gets. The transaction has to change the account before that, so that a key
/// that is still being checked is not stored afterwards.
pub async fn forget_all(connection: &mut MySqlConnection, account_id: &str) -> sqlx::Result<()> {
    let delete = sqlx::query!("DELETE FROM rbms_ai_credential WHERE account_id = ?", account_id);
    delete.execute(connection).await?;
    Ok(())
}

/// What is asked about a key is noted even if the player leaves before the service has answered.
impl Ai {
    /// The keys of a player. There is at most one for each service.
    pub async fn credentials(&self, account_id: &str) -> Result<Vec<Credential>> {
        let rows = sqlx::query_as!(
            CredentialRow,
            r#"SELECT provider, key_hint, model, created_at AS "created_at: Timestamp", last_validated_at, last_error_kind
               FROM rbms_ai_credential WHERE account_id = ? ORDER BY provider"#,
            account_id
        );
        let rows = rows.fetch_all(&self.database).await?;
        Ok(rows.into_iter().filter_map(CredentialRow::into_credential).collect())
    }

    async fn credential(&self, account_id: &str, provider: Provider) -> Result<Option<Credential>> {
        let credentials = self.credentials(account_id).await?;
        Ok(credentials.into_iter().find(|credential| credential.provider == provider))
    }

    /// Stores a key after its service has accepted it, in place of an older one. The model has to be chosen again.
    pub async fn register(&self, account_id: &str, provider: Provider, key: &str) -> Result<Credential> {
        let (ai, account_id, key) = (self.clone(), account_id.to_owned(), key.to_owned());
        let work = async move { ai.store_if_accepted(&account_id, provider, &key).await };
        self.background.complete(TASK, work).await
    }

    async fn store_if_accepted(&self, account_id: &str, provider: Provider, key: &str) -> Result<Credential> {
        let secrets = self.secrets()?;
        let started_at = Timestamp::now();
        let failure = provider.check_key(&self.outbound, key).await.err();
        if let Some(failure) = &failure
            && !is_authenticated(Some(failure))
        {
            return Err(failed(provider, failure));
        }
        let now = Timestamp::now().millis();
        let error_kind = failure.map(|failure| failure.kind);
        // Keys only have characters of one byte.
        let key_hint = &key[key.len().saturating_sub(HINT_LENGTH)..];
        let Sealed {
            ciphertext,
            iv,
            auth_tag,
            wrapped,
        } = secrets.seal(key, Binding { account_id, provider });
        let stored = sqlx::query!(
            "INSERT INTO rbms_ai_credential (account_id, provider, ciphertext, iv, auth_tag, wrapped_dek, dek_iv, dek_tag, kek_version,
                                             key_hint, model, last_validated_at, last_error_kind, updated_at)
             SELECT account.id, new.provider, new.ciphertext, new.iv, new.auth_tag, new.wrapped_dek, new.dek_iv, new.dek_tag,
                    new.kek_version, new.key_hint, NULL, new.last_validated_at, new.last_error_kind, new.updated_at
             FROM rbms_account account,
                  (SELECT ? AS provider, ? AS ciphertext, ? AS iv, ? AS auth_tag, ? AS wrapped_dek, ? AS dek_iv, ? AS dek_tag,
                          ? AS kek_version, ? AS key_hint, ? AS last_validated_at, ? AS last_error_kind, ? AS updated_at) AS new
             WHERE account.id = ? AND (account.linked_at IS NULL OR account.linked_at < ?) FOR SHARE OF account
             ON DUPLICATE KEY UPDATE ciphertext = new.ciphertext, iv = new.iv, auth_tag = new.auth_tag, wrapped_dek = new.wrapped_dek,
                dek_iv = new.dek_iv, dek_tag = new.dek_tag, kek_version = new.kek_version, key_hint = new.key_hint, model = NULL,
                last_validated_at = new.last_validated_at, last_error_kind = new.last_error_kind, updated_at = new.updated_at",
            provider.name(),
            ciphertext,
            iv,
            auth_tag,
            wrapped.wrapped_dek,
            wrapped.dek_iv,
            wrapped.dek_tag,
            wrapped.kek_version,
            key_hint,
            now,
            error_kind.map(FailureKind::name),
            now,
            account_id,
            started_at
        );
        let stored = stored.execute(&self.database).await.map_err(|error| not_stored(&error))?;
        // Somebody else may have got the account in the meantime.
        if stored.rows_affected() == 0 {
            return Err(Code::Unauthorized.into());
        }
        Ok(self.credential(account_id, provider).await?.unwrap_or_else(|| Credential {
            provider,
            key_hint: key_hint.to_owned(),
            model: None,
            created_at: now,
            last_validated_at: Some(now),
            last_error_kind: error_kind,
        }))
    }

    pub async fn choose_model(&self, account_id: &str, provider: Provider, model: &str) -> Result<Credential> {
        let update = sqlx::query!(
            "UPDATE rbms_ai_credential SET model = ?, updated_at = ? WHERE account_id = ? AND provider = ?",
            model,
            Timestamp::now().millis(),
            account_id,
            provider.name()
        );
        update.execute(&self.database).await?;
        self.credential(account_id, provider).await?.ok_or_else(not_found)
    }

    pub async fn forget(&self, account_id: &str, provider: Provider) -> Result<()> {
        let delete = sqlx::query!(
            "DELETE FROM rbms_ai_credential WHERE account_id = ? AND provider = ?",
            account_id,
            provider.name()
        );
        if delete.execute(&self.database).await?.rows_affected() == 0 {
            return Err(not_found());
        }
        Ok(())
    }

    /// Asks the service whether a stored key still works.
    pub async fn check_again(&self, account_id: &str, provider: Provider) -> Result<Credential> {
        let (ai, account_id) = (self.clone(), account_id.to_owned());
        let work = async move { ai.check_stored(&account_id, provider).await };
        self.background.complete(TASK, work).await
    }

    async fn check_stored(&self, account_id: &str, provider: Provider) -> Result<Credential> {
        let key = self.key(account_id, provider).await?;
        let failure = provider.check_key(&self.outbound, &key).await.err();
        self.note_check(account_id, provider, failure.as_ref()).await?;
        match failure {
            Some(failure) if !is_authenticated(Some(&failure)) => Err(failed(provider, &failure)),
            _ => self.credential(account_id, provider).await?.ok_or_else(not_found),
        }
    }

    pub async fn models(&self, account_id: &str, provider: Provider) -> Result<Vec<Model>> {
        let (ai, account_id) = (self.clone(), account_id.to_owned());
        let work = async move { ai.list_models(&account_id, provider).await };
        self.background.complete(TASK, work).await
    }

    async fn list_models(&self, account_id: &str, provider: Provider) -> Result<Vec<Model>> {
        let key = self.key(account_id, provider).await?;
        match provider.models(&self.outbound, &key).await {
            Ok(models) => Ok(models),
            Err(failure) => {
                self.note_refused_key(account_id, provider, &failure).await?;
                Err(failed(provider, &failure))
            }
        }
    }

    /// Remembers that a service does not know a key, so that its owner finds out.
    pub(super) async fn note_refused_key(&self, account_id: &str, provider: Provider, failure: &Failure) -> Result<()> {
        if failure.kind == FailureKind::InvalidKey {
            self.note_check(account_id, provider, Some(failure)).await?;
        }
        Ok(())
    }

    async fn note_check(&self, account_id: &str, provider: Provider, failure: Option<&Failure>) -> Result<()> {
        let now = Timestamp::now().millis();
        let update = sqlx::query!(
            "UPDATE rbms_ai_credential
             SET last_validated_at = COALESCE(?, last_validated_at), last_error_kind = ?, updated_at = ?
             WHERE account_id = ? AND provider = ?",
            is_authenticated(failure).then_some(now),
            failure.map(|failure| failure.kind.name()),
            now,
            account_id,
            provider.name()
        );
        update.execute(&self.database).await?;
        Ok(())
    }

    fn secrets(&self) -> Result<&SecretBox> {
        let secrets = self.secrets.as_ref().as_ref();
        secrets.map_err(|reason| RbmsError::from(Code::ServiceNotConfigured).with_reason(<&str>::from(reason)))
    }

    /// Reads a key for sending it to its service. If the server has a newer key of its own, this one is wrapped with that from now on.
    pub(super) async fn key(&self, account_id: &str, provider: Provider) -> Result<String> {
        let secrets = self.secrets()?;
        let row = sqlx::query!(
            "SELECT ciphertext, iv, auth_tag, wrapped_dek, dek_iv, dek_tag, kek_version
             FROM rbms_ai_credential WHERE account_id = ? AND provider = ?",
            account_id,
            provider.name()
        );
        let row = row.fetch_optional(&self.database).await?.ok_or_else(not_found)?;
        let sealed = Sealed {
            ciphertext: row.ciphertext,
            iv: row.iv,
            auth_tag: row.auth_tag,
            wrapped: Wrapped {
                wrapped_dek: row.wrapped_dek,
                dek_iv: row.dek_iv,
                dek_tag: row.dek_tag,
                kek_version: row.kek_version,
            },
        };
        let Opened { secret, rewrapped } = secrets
            .open(&sealed, Binding { account_id, provider })
            .map_err(|reason| match reason {
                Unreadable::UnknownKey => RbmsError::from(Code::ServiceNotConfigured).with_reason(UNKNOWN_SERVER_KEY),
                Unreadable::Tampered => RbmsError::from(Code::AiCredentialInvalid).with_reason(UNREADABLE),
            })?;
        if let Some(new) = rewrapped
            && let Err(error) = self.rewrap(account_id, provider, &sealed.wrapped, &new).await
        {
            // The old one still works, and the next request tries this again.
            tracing::warn!(number = error_number(&error), "a key for an AI service could not be wrapped again");
        }
        Ok(secret)
    }

    /// Only replaces what was read, because the player may have stored another key in the meantime.
    async fn rewrap(&self, account_id: &str, provider: Provider, old: &Wrapped, new: &Wrapped) -> sqlx::Result<()> {
        let update = sqlx::query!(
            "UPDATE rbms_ai_credential SET wrapped_dek = ?, dek_iv = ?, dek_tag = ?, kek_version = ?
             WHERE account_id = ? AND provider = ? AND kek_version = ? AND wrapped_dek = ? AND dek_iv = ?",
            new.wrapped_dek,
            new.dek_iv,
            new.dek_tag,
            new.kek_version,
            account_id,
            provider.name(),
            old.kek_version,
            old.wrapped_dek,
            old.dek_iv
        );
        update.execute(&self.database).await?;
        Ok(())
    }
}

/// Words a failure of a service for the pages.
pub fn failed(provider: Provider, failure: &Failure) -> RbmsError {
    let code = match failure.kind {
        FailureKind::InvalidKey => Code::AiCredentialInvalid,
        FailureKind::Forbidden => Code::AiProviderForbidden,
        FailureKind::ModelUnavailable => Code::AiModelUnavailable,
        FailureKind::Quota => Code::AiProviderQuota,
        FailureKind::RateLimited => Code::AiProviderRateLimited,
        FailureKind::Unavailable => Code::AiProviderUnavailable,
        FailureKind::Refused => Code::AiProviderRefused,
        FailureKind::Truncated => Code::AiOutputTruncated,
        FailureKind::InvalidOutput => Code::AiOutputInvalid,
        FailureKind::BadRequest => Code::AiProviderBadRequest,
    };
    let status = failure
        .http_status
        .map_or_else(|| "no answer".to_owned(), |status| format!("status {status}"));
    let error_type = failure.provider_error_type.as_deref().unwrap_or("no name for it");
    let error = RbmsError::from(code)
        .with_reason(failure.kind.name())
        .with_provider(provider.name(), failure.request_id.clone())
        .with_cause(format!("{}: {status}, {error_type}", provider.name()));
    match failure.retry_after_seconds {
        Some(seconds) => error.with_provider_wait(seconds),
        None => error,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::time::timeout;

    use super::*;
    use crate::rbms::{
        ai::testing::{AiServer, Reply},
        testing::read,
    };

    /// Leaves before a service answers, which takes a while from now on.
    async fn leave<T>(server: &AiServer, status: u16, work: impl Future<Output = Result<T>>) {
        server.stand_in.reply(Reply {
            status: Some(status),
            body: "{}".to_owned(),
            delay: Duration::from_millis(500),
            ..Reply::default()
        });
        assert!(timeout(Duration::from_millis(250), work).await.is_err());
        // Whatever goes on without the player ends within this time.
        tokio::time::sleep(Duration::from_secs(1)).await;
    }

    #[tokio::test]
    async fn remembers_what_a_service_said_even_when_the_player_has_left() {
        let server = AiServer::start("rbms_ai_key_left").await;
        let (owner, provider) = ("rbms-user-owner", Provider::Ollama);
        let error_kind = async || server.ai().credentials(owner).await.unwrap()[0].last_error_kind;
        leave(&server, 200, server.ai().register(owner, provider, "made-up-key-0123456789")).await;
        assert_eq!(server.ai().credentials(owner).await.unwrap().len(), 1);
        leave(&server, 403, server.ai().check_again(owner, provider)).await;
        assert_eq!(error_kind().await, Some(FailureKind::Forbidden));
        leave(&server, 401, server.ai().models(owner, provider)).await;
        assert_eq!(error_kind().await, Some(FailureKind::InvalidKey));
        server.stop().await;
    }

    #[tokio::test]
    async fn words_every_failure_like_the_original() {
        for (kind, code, status) in [
            (FailureKind::InvalidKey, "AI_CREDENTIAL_INVALID", 400),
            (FailureKind::Forbidden, "AI_PROVIDER_FORBIDDEN", 403),
            (FailureKind::ModelUnavailable, "AI_MODEL_UNAVAILABLE", 422),
            (FailureKind::Quota, "AI_PROVIDER_QUOTA", 402),
            (FailureKind::RateLimited, "AI_PROVIDER_RATE_LIMITED", 429),
            (FailureKind::Unavailable, "AI_PROVIDER_UNAVAILABLE", 502),
            (FailureKind::Refused, "AI_PROVIDER_REFUSED", 422),
            (FailureKind::Truncated, "AI_OUTPUT_TRUNCATED", 502),
            (FailureKind::InvalidOutput, "AI_OUTPUT_INVALID", 502),
            (FailureKind::BadRequest, "AI_PROVIDER_BAD_REQUEST", 502),
        ] {
            let failure = Failure {
                request_id: Some("req_1".to_owned()),
                http_status: Some(418),
                provider_error_type: Some("teapot".to_owned()),
                retry_after_seconds: Some(3),
                ..kind.into()
            };
            let answer = read(failed(Provider::Openai, &failure)).await;
            assert_eq!((answer.status, answer.code()), (status, code));
            let details = serde_json::json!({
                "reason": kind.name(), "provider": "openai", "request_id": "req_1", "retry_after_seconds": 3
            });
            assert_eq!(answer.body["error"]["details"], details);
        }
    }
}
