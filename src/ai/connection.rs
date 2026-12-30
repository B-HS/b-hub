use garde::Validate;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::FromRow;

use super::{
    Ai, ProviderName,
    codex::{CodexClient, CodexCredentials},
    key::hint,
    model::replace_models,
    provider::{Client, ModelInfo},
    usage::{self, Consumer, Tokens, day_of},
};
use crate::{
    error::{AppError, Result, retry_locked},
    extract::read_part,
    time::Timestamp,
};

const MAX_DETAIL_CHARS: usize = 255;
/// How a connection was made that only has a key.
pub(super) const API_KEY: &str = "apikey";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, strum::IntoStaticStr)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum ConnectionStatus {
    Active,
    Disabled,
    /// The provider no longer accepts the credentials.
    ReauthRequired,
}

/// What people may set the status of a connection to. Only its provider decides whether it has to be set up again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NewStatus {
    Active,
    Disabled,
}

impl ConnectionStatus {
    pub(super) fn name(self) -> &'static str {
        self.into()
    }
}

impl From<NewStatus> for ConnectionStatus {
    fn from(status: NewStatus) -> Self {
        match status {
            NewStatus::Active => Self::Active,
            NewStatus::Disabled => Self::Disabled,
        }
    }
}

/// The connection of a user to a provider. There is one per provider.
#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Connection {
    pub id: i32,
    pub provider: String,
    pub auth_type: String,
    pub status: String,
    pub status_detail: Option<String>,
    pub display_name: String,
    pub last_used_at: Option<Timestamp>,
    pub last_refreshed_at: Option<Timestamp>,
    pub models_fetched_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct NewConnection {
    provider: ProviderName,
    #[garde(inner(length(chars, max = 100)))]
    display_name: Option<String>,
    /// An [`ApiKey`], or for Codex also [`NewCodexCredentials`].
    credentials: Value,
}

/// Either the complete tokens of a sign-in or a single access token.
#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct NewCodexCredentials {
    #[garde(inner(length(min = 1, max = 8192)))]
    id_token: Option<String>,
    #[garde(length(min = 1, max = 8192))]
    access_token: String,
    #[garde(inner(length(min = 1, max = 8192)))]
    refresh_token: Option<String>,
    #[garde(inner(length(max = 255)))]
    account_id: Option<String>,
    #[garde(inner(length(max = 64)))]
    last_refresh: Option<String>,
}

#[derive(Serialize, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct ApiKey {
    #[garde(length(min = 1, max = 512))]
    pub(super) api_key: String,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct ConnectionChanges {
    #[garde(inner(length(chars, max = 100)))]
    display_name: Option<String>,
    status: Option<NewStatus>,
}

/// A connection that may be used, with its credentials still encrypted.
pub struct UsableConnection {
    pub id: i32,
    pub user_id: String,
    pub provider: ProviderName,
    pub models_fetched_at: Option<Timestamp>,
    /// Changes with every new key.
    pub checked_at: Option<Timestamp>,
    auth_type: String,
    credentials: String,
}

/// Credentials to store, with how the user obtained them and what they give access to.
struct Checked {
    provider: ProviderName,
    encrypted: String,
    /// The end of a key.
    hint: Option<String>,
    auth_type: &'static str,
    models: Vec<ModelInfo>,
}

macro_rules! select_connections {
    ($condition:literal, $($argument:expr),+ $(,)?) => {
        sqlx::query_as!(
            Connection,
            r#"SELECT id, provider, auth_type, status, status_detail, COALESCE(display_name, provider) AS "display_name!",
                      last_used_at, last_refreshed_at, models_fetched_at, created_at, updated_at
               FROM ai_providers WHERE "# + $condition,
            $($argument),+
        )
    };
}

impl Ai {
    pub async fn connections(&self, user_id: &str) -> sqlx::Result<Vec<Connection>> {
        select_connections!("user_id = ? ORDER BY created_at DESC, id DESC", user_id)
            .fetch_all(&self.database)
            .await
    }

    /// Stores credentials that the provider accepts together with the models it offers, replacing those of an earlier connection.
    pub async fn connect(&self, user_id: &str, new: NewConnection) -> Result<Connection> {
        let has_key = new.credentials.get("apiKey").is_some();
        let checked = match new.provider {
            ProviderName::Codex if !has_key => self.check_codex(read_part("credentials", new.credentials)?).await?,
            // Pages from before the two were told apart send keys under the name of the login.
            ProviderName::Codex => {
                self.check_key(ProviderName::OpenAi, read_part("credentials", new.credentials)?)
                    .await?
            }
            provider => self.check_key(provider, read_part("credentials", new.credentials)?).await?,
        };
        let store = || self.store_connection(user_id, new.display_name.as_deref(), &checked);
        Ok(retry_locked(store).await?)
    }

    async fn store_connection(&self, user_id: &str, display_name: Option<&str>, checked: &Checked) -> sqlx::Result<Connection> {
        let now = Timestamp::now();
        let mut transaction = self.database.begin().await?;
        sqlx::query!(
            "
            INSERT INTO ai_providers (user_id, provider, auth_type, credentials, key_hint, display_name, checked_at, models_fetched_at)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?) AS new
            ON DUPLICATE KEY UPDATE auth_type = new.auth_type, credentials = new.credentials, key_hint = new.key_hint,
                                    status = 'active', status_detail = NULL, checked_at = new.checked_at,
                                    display_name = COALESCE(new.display_name, ai_providers.display_name),
                                    models_fetched_at = new.models_fetched_at, updated_at = ?
            ",
            user_id,
            checked.provider.as_str(),
            checked.auth_type,
            checked.encrypted,
            checked.hint,
            display_name,
            now,
            now,
            now
        )
        .execute(&mut *transaction)
        .await?;
        let id = sqlx::query_scalar!(
            "SELECT id FROM ai_providers WHERE user_id = ? AND provider = ?",
            user_id,
            checked.provider.as_str()
        )
        .fetch_one(&mut *transaction)
        .await?;
        replace_models(&mut transaction, id, &checked.models, now).await?;
        let connection = select_connections!("id = ?", id).fetch_one(&mut *transaction).await?;
        transaction.commit().await?;
        Ok(connection)
    }

    async fn check_key(&self, provider: ProviderName, key: ApiKey) -> Result<Checked> {
        Ok(Checked {
            provider,
            encrypted: self.keys.encrypt(&key).await?,
            hint: Some(hint(&key.api_key)),
            auth_type: API_KEY,
            models: check(&self.key_client(provider, key)).await?,
        })
    }

    async fn check_codex(&self, new: NewCodexCredentials) -> Result<Checked> {
        let (credentials, auth_type) = if let Some((id_token, refresh_token)) = new.id_token.zip(new.refresh_token) {
            let credentials = CodexCredentials {
                id_token: Some(id_token),
                access_token: new.access_token,
                refresh_token: Some(refresh_token),
                account_id: new.account_id,
                last_refresh: Some(new.last_refresh.unwrap_or_else(|| Timestamp::now().to_string())),
            };
            (credentials.with_account()?, "oauth")
        } else {
            let account_id = match new.account_id.filter(|id| !id.is_empty()) {
                Some(account_id) => account_id,
                None => self.codex_account(&new.access_token).await?,
            };
            let credentials = CodexCredentials {
                id_token: None,
                access_token: new.access_token,
                refresh_token: None,
                account_id: Some(account_id),
                last_refresh: None,
            };
            (credentials, "token")
        };
        Ok(Checked {
            provider: ProviderName::Codex,
            encrypted: self.keys.encrypt(&credentials).await?,
            hint: None,
            auth_type,
            models: check(&Client::Codex(CodexClient::new(self.outbound.clone(), credentials)?)).await?,
        })
    }

    pub async fn change_connection(&self, user_id: &str, id: i32, changes: ConnectionChanges) -> Result<Connection> {
        let status = changes.status.map(|status| ConnectionStatus::from(status).name());
        sqlx::query!(
            "
            UPDATE ai_providers
            SET display_name = COALESCE(?, display_name), status_detail = IF(? IS NULL, status_detail, NULL),
                status = COALESCE(?, status), updated_at = ?
            WHERE id = ? AND user_id = ?
            ",
            changes.display_name,
            status,
            status,
            Timestamp::now(),
            id,
            user_id
        )
        .execute(&self.database)
        .await?;
        select_connections!("id = ? AND user_id = ?", id, user_id)
            .fetch_optional(&self.database)
            .await?
            .ok_or(AppError::AiProviderNotFound)
    }

    pub async fn delete_connection(&self, user_id: &str, id: i32) -> Result<()> {
        let deleted = sqlx::query!("DELETE FROM ai_providers WHERE id = ? AND user_id = ?", id, user_id)
            .execute(&self.database)
            .await?;
        if deleted.rows_affected() == 0 {
            return Err(AppError::AiProviderNotFound);
        }
        Ok(())
    }

    /// Finds the connection to a provider, unless it is switched off or must be set up again.
    pub(super) async fn usable_connection(&self, user_id: &str, provider: ProviderName) -> Result<UsableConnection> {
        let row = sqlx::query!(
            r#"
            SELECT id, auth_type, credentials, status, status_detail, models_fetched_at AS "models_fetched_at: Timestamp",
                   checked_at AS "checked_at: Timestamp"
            FROM ai_providers
            WHERE user_id = ? AND provider = ?
            "#,
            user_id,
            provider.as_str()
        )
        .fetch_optional(&self.database)
        .await?
        .filter(|row| row.status != ConnectionStatus::Disabled.name())
        .ok_or(AppError::AiProviderNotFound)?;
        if row.status == ConnectionStatus::ReauthRequired.name() {
            return Err(AppError::AiReauthRequired(row.status_detail.unwrap_or_default()));
        }
        Ok(UsableConnection {
            id: row.id,
            user_id: user_id.to_owned(),
            provider,
            models_fetched_at: row.models_fetched_at,
            checked_at: row.checked_at,
            auth_type: row.auth_type,
            credentials: row.credentials,
        })
    }

    /// Prepares the credentials of a connection for use.
    pub(super) async fn open(&self, connection: &UsableConnection) -> Result<Client> {
        if connection.auth_type == API_KEY {
            let key = self.keys.decrypt(&connection.credentials).await?;
            return Ok(self.key_client(connection.provider, key));
        }
        let stored: CodexCredentials = self.keys.decrypt(&connection.credentials).await?;
        let credentials = self.fresh_codex_credentials(connection.id, stored).await?;
        Ok(Client::Codex(CodexClient::new(self.outbound.clone(), credentials)?))
    }

    fn key_client(&self, provider: ProviderName, ApiKey { api_key: key }: ApiKey) -> Client {
        let outbound = self.outbound.clone();
        match provider {
            ProviderName::Anthropic => Client::Anthropic { outbound, key },
            ProviderName::Ollama => Client::Ollama { outbound, key },
            ProviderName::OpenAi | ProviderName::Codex => Client::Codex(CodexClient::with_key(outbound, key)),
        }
    }

    /// Records that a provider refused the credentials for good, if that is what happened.
    pub(super) async fn note_refusal(&self, connection: &UsableConnection, error: &AppError) {
        if let AppError::AiReauthRequired(reason) = error {
            self.require_reconnecting(connection.id, &connection.credentials, reason).await;
        }
    }

    /// Marks a connection whose credentials, given as they are stored, are of no use any more. If the user has connected again since
    /// they were read, the new ones are not affected.
    pub(super) async fn require_reconnecting(&self, connection_id: i32, encrypted: &str, reason: &str) {
        let detail: String = reason.chars().take(MAX_DETAIL_CHARS).collect();
        let updated = sqlx::query!(
            "UPDATE ai_providers SET status = ?, status_detail = ?, updated_at = ? WHERE id = ? AND credentials = ?",
            ConnectionStatus::ReauthRequired.name(),
            detail,
            Timestamp::now(),
            connection_id,
            encrypted
        )
        .execute(&self.database)
        .await;
        if let Err(error) = updated {
            tracing::error!(%error, connection_id, "a refused connection could not be marked");
        }
    }

    /// Remembers an answer, which the user has paid for.
    pub(super) fn record_usage(&self, connection: &UsableConnection, tokens: Tokens) {
        let database = self.database.clone();
        let (connection_id, user_id) = (connection.id, connection.user_id.clone());
        let now = Timestamp::now();
        self.background.write("ai connection usage", async move {
            let day = day_of(now);
            retry_locked(|| usage::add(&database, &user_id, Consumer::Hub, &day, 1, tokens)).await?;
            sqlx::query!(
                "UPDATE ai_providers SET last_used_at = ?, updated_at = ? WHERE id = ?",
                now,
                now,
                connection_id
            )
            .execute(&database)
            .await
            .map(drop)
        });
    }
}

/// Uses credentials once, because storing them only makes sense when they work. Returns the models that they give access to.
async fn check(client: &Client) -> Result<Vec<ModelInfo>> {
    let models = client.models().await;
    models.map_err(|error| AppError::AiCredentialsInvalid(error.report().description))
}
