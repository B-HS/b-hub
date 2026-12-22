use garde::Validate;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use super::{
    Ai, ProviderName,
    codex::{CodexClient, CodexCredentials},
    provider::Client,
};
use crate::{
    error::{AppError, Result},
    time::Timestamp,
};

const MAX_DETAIL_CHARS: usize = 255;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, strum::IntoStaticStr)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum ConnectionStatus {
    Active,
    Disabled,
    /// The provider no longer accepts the credentials.
    #[serde(skip_deserializing)]
    ReauthRequired,
}

impl ConnectionStatus {
    fn name(self) -> &'static str {
        self.into()
    }
}

/// The connection of a user to a provider. There is one per provider.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Connection {
    id: i32,
    provider: String,
    auth_type: String,
    status: String,
    status_detail: Option<String>,
    display_name: String,
    last_used_at: Option<Timestamp>,
    last_refreshed_at: Option<Timestamp>,
    models_fetched_at: Option<Timestamp>,
    created_at: Timestamp,
    updated_at: Timestamp,
}

#[derive(Deserialize, Validate)]
#[serde(tag = "provider", rename_all = "lowercase", rename_all_fields = "camelCase")]
#[garde(allow_unvalidated)]
pub enum NewConnection {
    Codex {
        #[garde(inner(length(chars, max = 100)))]
        display_name: Option<String>,
        #[garde(dive)]
        credentials: NewCodexCredentials,
    },
    Anthropic {
        #[garde(inner(length(chars, max = 100)))]
        display_name: Option<String>,
        #[garde(dive)]
        credentials: ApiKey,
    },
    Ollama {
        #[garde(inner(length(chars, max = 100)))]
        display_name: Option<String>,
        #[garde(dive)]
        credentials: ApiKey,
    },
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
    api_key: String,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct ConnectionChanges {
    #[garde(inner(length(chars, max = 100)))]
    display_name: Option<String>,
    status: Option<ConnectionStatus>,
}

/// A connection that may be used, with its credentials still encrypted.
pub struct UsableConnection {
    pub id: i32,
    pub provider: ProviderName,
    credentials: String,
}

/// Credentials to store, with how the user obtained them.
struct Checked {
    encrypted: String,
    auth_type: &'static str,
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

    /// Stores credentials that the provider accepts, replacing those of an earlier connection.
    pub async fn connect(&self, user_id: &str, new: NewConnection) -> Result<Connection> {
        let (provider, display_name, checked) = match new {
            NewConnection::Codex { display_name, credentials } => (ProviderName::Codex, display_name, self.check_codex(credentials).await?),
            NewConnection::Anthropic { display_name, credentials } => (
                ProviderName::Anthropic,
                display_name,
                self.check_key(ProviderName::Anthropic, credentials).await?,
            ),
            NewConnection::Ollama { display_name, credentials } => (
                ProviderName::Ollama,
                display_name,
                self.check_key(ProviderName::Ollama, credentials).await?,
            ),
        };
        sqlx::query!(
            "
            INSERT INTO ai_providers (user_id, provider, auth_type, credentials, display_name)
            VALUES (?, ?, ?, ?, ?) AS new
            ON DUPLICATE KEY UPDATE auth_type = new.auth_type, credentials = new.credentials, status = 'active', status_detail = NULL,
                                    display_name = COALESCE(new.display_name, ai_providers.display_name), updated_at = ?
            ",
            user_id,
            provider.as_str(),
            checked.auth_type,
            checked.encrypted,
            display_name,
            Timestamp::now()
        )
        .execute(&self.database)
        .await?;
        select_connections!("user_id = ? AND provider = ?", user_id, provider.as_str())
            .fetch_one(&self.database)
            .await
            .map_err(AppError::from)
    }

    async fn check_key(&self, provider: ProviderName, key: ApiKey) -> Result<Checked> {
        let encrypted = self.encrypt(&key).await?;
        check(&self.key_client(provider, key)).await?;
        Ok(Checked {
            encrypted,
            auth_type: "apikey",
        })
    }

    async fn check_codex(&self, new: NewCodexCredentials) -> Result<Checked> {
        let (credentials, auth_type) = match new.id_token.zip(new.refresh_token) {
            Some((id_token, refresh_token)) => {
                let credentials = CodexCredentials {
                    id_token: Some(id_token),
                    access_token: new.access_token,
                    refresh_token: Some(refresh_token),
                    account_id: new.account_id,
                    last_refresh: Some(new.last_refresh.unwrap_or_else(|| Timestamp::now().to_string())),
                };
                (credentials.with_account()?, "oauth")
            }
            None => {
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
            }
        };
        let encrypted = self.encrypt(&credentials).await?;
        check(&Client::Codex(CodexClient::new(self.outbound.clone(), credentials)?)).await?;
        Ok(Checked { encrypted, auth_type })
    }

    pub async fn change_connection(&self, user_id: &str, id: i32, changes: ConnectionChanges) -> Result<Connection> {
        let status = changes.status.map(ConnectionStatus::name);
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
            "SELECT id, credentials, status, status_detail FROM ai_providers WHERE user_id = ? AND provider = ?",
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
            provider,
            credentials: row.credentials,
        })
    }

    /// Prepares the credentials of a connection for use.
    pub(super) async fn open(&self, connection: &UsableConnection) -> Result<Client> {
        if connection.provider != ProviderName::Codex {
            let key = self.decrypt(&connection.credentials).await?;
            return Ok(self.key_client(connection.provider, key));
        }
        let stored: CodexCredentials = self.decrypt(&connection.credentials).await?;
        let credentials = self.fresh_codex_credentials(connection.id, stored).await?;
        Ok(Client::Codex(CodexClient::new(self.outbound.clone(), credentials)?))
    }

    fn key_client(&self, provider: ProviderName, ApiKey { api_key: key }: ApiKey) -> Client {
        let outbound = self.outbound.clone();
        if provider == ProviderName::Anthropic {
            Client::Anthropic { outbound, key }
        } else {
            Client::Ollama { outbound, key }
        }
    }

    /// Records that a provider refused the credentials for good, if that is what happened.
    pub(super) async fn note_refusal(&self, connection_id: i32, error: &AppError) {
        if let AppError::AiReauthRequired(reason) = error {
            self.require_reconnecting(connection_id, reason).await;
        }
    }

    pub(super) async fn require_reconnecting(&self, connection_id: i32, reason: &str) {
        let detail: String = reason.chars().take(MAX_DETAIL_CHARS).collect();
        let updated = sqlx::query!(
            "UPDATE ai_providers SET status = ?, status_detail = ?, updated_at = ? WHERE id = ?",
            ConnectionStatus::ReauthRequired.name(),
            detail,
            Timestamp::now(),
            connection_id
        )
        .execute(&self.database)
        .await;
        if let Err(error) = updated {
            tracing::error!(%error, connection_id, "a refused connection could not be marked");
        }
    }

    pub(super) fn record_usage(&self, connection_id: i32) {
        let database = self.database.clone();
        let now = Timestamp::now();
        self.background.write("ai connection usage", async move {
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

    pub(super) async fn encrypt(&self, credentials: &impl Serialize) -> Result<String> {
        Ok(self.cipher()?.encrypt(&serde_json::to_string(credentials)?).await)
    }

    pub(super) async fn decrypt<T: DeserializeOwned>(&self, encrypted: &str) -> Result<T> {
        let invalid = |error: &dyn std::error::Error| AppError::AiCredentialsInvalid(error.to_string());
        let text = self.cipher()?.decrypt(encrypted).await.map_err(|error| invalid(&error))?;
        serde_json::from_str(&text).map_err(|error| invalid(&error))
    }
}

/// Uses credentials once, because storing them only makes sense when they work.
async fn check(client: &Client) -> Result<()> {
    match client.models().await {
        Ok(_) => Ok(()),
        Err(error) => Err(AppError::AiCredentialsInvalid(error.report().description)),
    }
}
