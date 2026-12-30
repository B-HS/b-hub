//! The keys of players for the AI services, which the hub stores for all applications. Nobody ever sees one again, not even its owner.
//! The model that answers is chosen for each game account.

use std::collections::HashMap;

use serde::Serialize;
use sqlx::MySqlConnection;

use super::{
    Ai,
    provider::{Failure, FailureKind, Model, Provider},
    secret_box::{Binding, Sealed, Wrapped},
};
use crate::{
    ai::{FormerKey, StoredKey, Verdict},
    error::{AppError, error_number},
    rbms::error::{Code, RbmsError, Result},
    time::Timestamp,
};

/// What talking to a service about a key is called in the list of the work that is not finished.
const TASK: &str = "rbms ai key";
const NOT_FOUND: &str = "credential_not_found";
const UNREADABLE: &str = "credential_undecryptable";
const NOT_CONFIGURED: &str = "ai_credential_kek_missing";
const NOT_STORED: &str = "ai_credential_write_failed";
/// Shown with a connection that has to be set up again.
const REFUSED: &str = "the service does not accept this key, re-register required";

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

impl Credential {
    fn new(provider: Provider, key: StoredKey, model: Option<String>) -> Self {
        Self {
            provider,
            key_hint: key.hint,
            model,
            created_at: key.created_at.millis(),
            last_validated_at: key.checked_at.map(Timestamp::millis),
            last_error_kind: if key.is_refused {
                Some(FailureKind::InvalidKey)
            } else {
                key.complaint.and_then(|kind| kind.parse().ok())
            },
        }
    }
}

/// A key that is refused somewhere may still be the right one. Its owner is only warned.
fn is_authenticated(failure: Option<&Failure>) -> bool {
    failure.is_none_or(|failure| failure.kind == FailureKind::Forbidden)
}

/// Words why a key cannot be stored or read. What was to be stored is left out, even though it is encrypted.
fn worded(error: &AppError) -> RbmsError {
    match error {
        AppError::ServiceNotConfigured => RbmsError::from(Code::ServiceNotConfigured).with_reason(NOT_CONFIGURED),
        AppError::AiCredentialsInvalid(_) => RbmsError::from(Code::AiCredentialInvalid).with_reason(UNREADABLE),
        AppError::InternalError(error) => {
            let number = error.downcast_ref().and_then(error_number).unwrap_or_default();
            RbmsError::internal(format!("a key for an AI service could not be stored because of error {number}")).with_reason(NOT_STORED)
        }
        _ => RbmsError::internal("a key for an AI service could not be stored".to_owned()).with_reason(NOT_STORED),
    }
}

pub fn not_found() -> RbmsError {
    RbmsError::from(Code::AiCredentialNotFound).with_reason(NOT_FOUND)
}

/// Takes all that belongs to the previous owner out of an account that somebody else gets.
pub async fn forget_all(connection: &mut MySqlConnection, account_id: &str) -> sqlx::Result<()> {
    let models = sqlx::query!("DELETE FROM rbms_ai_model WHERE account_id = ?", account_id);
    models.execute(&mut *connection).await?;
    let former = sqlx::query!("DELETE FROM rbms_ai_credential WHERE account_id = ?", account_id);
    former.execute(connection).await?;
    Ok(())
}

/// What is asked about a key is noted even if the player leaves before the service has answered.
impl Ai {
    /// The user of the hub whose keys an account uses.
    pub(super) async fn owner(&self, account_id: &str) -> Result<Option<String>> {
        let owner = sqlx::query_scalar!("SELECT user_id FROM rbms_account WHERE id = ?", account_id);
        Ok(owner.fetch_optional(&self.database).await?.flatten())
    }

    async fn stored_key(&self, account_id: &str, provider: Provider) -> Result<StoredKey> {
        let owner = self.owner(account_id).await?.ok_or_else(not_found)?;
        self.keys.find(&owner, provider.into()).await?.ok_or_else(not_found)
    }

    /// The keys of a player. There is at most one for each service.
    pub async fn credentials(&self, account_id: &str) -> Result<Vec<Credential>> {
        let Some(owner) = self.owner(account_id).await? else {
            return Ok(Vec::new());
        };
        let models = sqlx::query!("SELECT provider, model FROM rbms_ai_model WHERE account_id = ?", account_id);
        let models = models.fetch_all(&self.database).await?;
        let mut models: HashMap<_, _> = models.into_iter().map(|row| (row.provider, row.model)).collect();
        let keys = self.keys.list(&owner).await?.into_iter();
        let credentials = keys.filter_map(|key| {
            let provider = Provider::of(key.provider)?;
            Some(Credential::new(provider, key, models.remove(provider.name())))
        });
        Ok(credentials.collect())
    }

    async fn credential(&self, account_id: &str, provider: Provider) -> Result<Credential> {
        let credentials = self.credentials(account_id).await?;
        let credential = credentials.into_iter().find(|credential| credential.provider == provider);
        credential.ok_or_else(not_found)
    }

    /// Stores a key after its service has accepted it, in place of an older one. The model has to be chosen again.
    pub async fn register(&self, account_id: &str, provider: Provider, key: &str) -> Result<Credential> {
        let (ai, account_id, key) = (self.clone(), account_id.to_owned(), key.to_owned());
        let work = async move { ai.store_if_accepted(&account_id, provider, &key).await };
        self.background.complete(TASK, work).await
    }

    async fn store_if_accepted(&self, account_id: &str, provider: Provider, key: &str) -> Result<Credential> {
        if !self.keys.is_configured() {
            return Err(worded(&AppError::ServiceNotConfigured));
        }
        let owner = self.owner(account_id).await?.ok_or(Code::HubAccountRequired)?;
        let failure = provider.check_key(&self.outbound, key).await.err();
        if let Some(failure) = &failure
            && !is_authenticated(Some(failure))
        {
            return Err(failed(provider, failure));
        }
        // Somebody else may have got the account in the meantime.
        if self.owner(account_id).await?.as_ref() != Some(&owner) {
            return Err(Code::Unauthorized.into());
        }
        let complaint = failure.map(|failure| failure.kind.name());
        let stored = self.keys.store(&owner, provider.into(), key, complaint).await;
        stored.map_err(|error| worded(&error))?;
        self.forget_model(account_id, provider).await?;
        self.credential(account_id, provider).await
    }

    async fn forget_model(&self, account_id: &str, provider: Provider) -> Result<()> {
        let delete = sqlx::query!(
            "DELETE FROM rbms_ai_model WHERE account_id = ? AND provider = ?",
            account_id,
            provider.name()
        );
        delete.execute(&self.database).await?;
        Ok(())
    }

    pub async fn choose_model(&self, account_id: &str, provider: Provider, model: &str) -> Result<Credential> {
        self.stored_key(account_id, provider).await?;
        let choose = sqlx::query!(
            "INSERT INTO rbms_ai_model (account_id, provider, model) VALUES (?, ?, ?) AS new ON DUPLICATE KEY UPDATE model = new.model",
            account_id,
            provider.name(),
            model
        );
        choose.execute(&self.database).await?;
        self.credential(account_id, provider).await
    }

    /// Takes the key away from every application of the hub.
    pub async fn forget(&self, account_id: &str, provider: Provider) -> Result<()> {
        let owner = self.owner(account_id).await?.ok_or_else(not_found)?;
        if !self.keys.forget(&owner, provider.into()).await? {
            return Err(not_found());
        }
        self.forget_model(account_id, provider).await
    }

    /// Asks the service whether a stored key still works.
    pub async fn check_again(&self, account_id: &str, provider: Provider) -> Result<Credential> {
        let (ai, account_id) = (self.clone(), account_id.to_owned());
        let work = async move { ai.check_stored(&account_id, provider).await };
        self.background.complete(TASK, work).await
    }

    async fn check_stored(&self, account_id: &str, provider: Provider) -> Result<Credential> {
        let stored = self.stored_key(account_id, provider).await?;
        let failure = provider.check_key(&self.outbound, &self.open(&stored).await?).await.err();
        self.note_check(&stored, failure.as_ref()).await?;
        match failure {
            Some(failure) if !is_authenticated(Some(&failure)) => Err(failed(provider, &failure)),
            _ => self.credential(account_id, provider).await,
        }
    }

    pub async fn models(&self, account_id: &str, provider: Provider) -> Result<Vec<Model>> {
        let (ai, account_id) = (self.clone(), account_id.to_owned());
        let work = async move { ai.list_models(&account_id, provider).await };
        self.background.complete(TASK, work).await
    }

    async fn list_models(&self, account_id: &str, provider: Provider) -> Result<Vec<Model>> {
        let stored = self.stored_key(account_id, provider).await?;
        match provider.models(&self.outbound, &self.open(&stored).await?).await {
            Ok(models) => Ok(models),
            Err(failure) => {
                self.note_refused_key(&stored, &failure).await?;
                Err(failed(provider, &failure))
            }
        }
    }

    /// Remembers that a service does not know a key, so that its owner finds out.
    pub(super) async fn note_refused_key(&self, key: &StoredKey, failure: &Failure) -> Result<()> {
        if failure.kind == FailureKind::InvalidKey {
            self.note_check(key, Some(failure)).await?;
        }
        Ok(())
    }

    async fn note_check(&self, key: &StoredKey, failure: Option<&Failure>) -> Result<()> {
        let verdict = match failure.map(|failure| failure.kind) {
            Some(FailureKind::InvalidKey) => Verdict::Refused(REFUSED),
            Some(kind) if !is_authenticated(failure) => Verdict::Failed(kind.name()),
            kind => Verdict::Accepted(kind.map(FailureKind::name)),
        };
        Ok(self.keys.note(key, verdict).await?)
    }

    /// Reads a key for sending it to its service.
    async fn open(&self, key: &StoredKey) -> Result<String> {
        self.keys.open(key).await.map_err(|error| worded(&error))
    }

    /// The key that an account uses for a service, together with what is stored of it.
    pub(super) async fn key(&self, account_id: &str, provider: Provider) -> Result<(StoredKey, String)> {
        let stored = self.stored_key(account_id, provider).await?;
        let secret = self.open(&stored).await?;
        Ok((stored, secret))
    }

    /// Hands the keys that were stored here over to the hub. Their rows stay, but none is handed over twice, so that one that its owner
    /// removes afterwards does not come back. Those of an account without a user of the hub wait until it is linked to one.
    pub async fn hand_over_keys(&self, account_id: Option<&str>) -> Result<(), AppError> {
        let Ok(former) = &*self.former else {
            return Ok(());
        };
        if !self.keys.is_configured() {
            return Ok(());
        }
        let rows = sqlx::query!(
            r#"SELECT credential.account_id, account.user_id AS "user_id!", credential.provider, credential.ciphertext, credential.iv,
                      credential.auth_tag, credential.wrapped_dek, credential.dek_iv, credential.dek_tag, credential.kek_version,
                      credential.created_at AS "created_at: Timestamp"
               FROM rbms_ai_credential AS credential JOIN rbms_account AS account ON account.id = credential.account_id
               WHERE credential.moved_at IS NULL AND account.user_id IS NOT NULL AND account.id = COALESCE(?, account.id)"#,
            account_id
        );
        for row in rows.fetch_all(&self.database).await? {
            let Ok(provider) = row.provider.parse::<Provider>() else {
                continue;
            };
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
            let binding = Binding {
                account_id: &row.account_id,
                provider,
            };
            let key = match former.open(&sealed, binding) {
                Ok(key) => key,
                Err(reason) => {
                    tracing::warn!(
                        ?reason,
                        provider = provider.name(),
                        "a key of rbms for an AI service cannot be read"
                    );
                    continue;
                }
            };
            let key = FormerKey {
                user_id: row.user_id,
                provider: provider.into(),
                key,
                created_at: row.created_at,
            };
            self.keys.adopt(&key).await?;
            sqlx::query!(
                "UPDATE rbms_ai_credential SET moved_at = ? WHERE account_id = ? AND provider = ?",
                Timestamp::now(),
                row.account_id,
                provider.name()
            )
            .execute(&self.database)
            .await?;
        }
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
