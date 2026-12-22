use std::{sync::Arc, time::Duration};

use better_auth_port::ProviderCredentials;
use reqwest::{Method, Response, StatusCode};
use serde::{Deserialize, Serialize};
use sqlx::MySqlPool;
use tokio::{sync::Mutex, time::Instant};

use crate::{
    error::{AppError, Result},
    outbound::Outbound,
};

const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const FILES_URL: &str = "https://www.googleapis.com/drive/v3/files";
const TOKEN_EXPIRY_MARGIN: Duration = Duration::from_mins(1);

/// The Google Drive of the administrator, where large files are kept.
#[derive(Clone)]
pub struct GoogleDrive {
    database: MySqlPool,
    outbound: Outbound,
    credentials: Option<Arc<ProviderCredentials>>,
    root_folder_id: Arc<str>,
    token: Arc<Mutex<Option<AccessToken>>>,
}

struct AccessToken {
    value: String,
    expires_at: Instant,
}

/// What the upload server needs to store a file on Google Drive itself.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DriveAccess {
    access_token: String,
    root_folder_id: String,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    expires_in: u64,
}

impl GoogleDrive {
    pub fn new(database: MySqlPool, outbound: Outbound, credentials: Option<ProviderCredentials>, root_folder_id: String) -> Self {
        Self {
            database,
            outbound,
            credentials: credentials.map(Arc::new),
            root_folder_id: root_folder_id.into(),
            token: Arc::default(),
        }
    }

    pub async fn access(&self) -> Result<DriveAccess> {
        match self.access_token().await {
            Ok(Some(access_token)) => Ok(DriveAccess {
                access_token,
                root_folder_id: self.root_folder_id.to_string(),
            }),
            Ok(None) => Err(AppError::DriveL3UploadFailed),
            Err(error) => {
                tracing::error!(%error, "Google did not renew the access to the drive");
                Err(AppError::DriveL3UploadFailed)
            }
        }
    }

    /// Opens a file for reading. Returns `None` when no drive is connected.
    pub async fn open(&self, id: &str) -> Result<Option<Response>> {
        let failed = |error: reqwest::Error| {
            tracing::error!(%error, "Google Drive did not send a file");
            AppError::DriveL3DownloadFailed
        };
        let Some(token) = self.access_token().await.map_err(failed)? else {
            return Ok(None);
        };
        let response = self
            .outbound
            .get(format!("{FILES_URL}/{id}?alt=media&supportsAllDrives=true"))
            .bearer_auth(token)
            .send()
            .await
            .and_then(Response::error_for_status)
            .map_err(failed)?;
        Ok(Some(response))
    }

    pub async fn delete(&self, id: &str) -> Result<(), reqwest::Error> {
        let Some(token) = self.access_token().await? else {
            return Ok(());
        };
        let response = self
            .outbound
            .request(Method::DELETE, format!("{FILES_URL}/{id}?supportsAllDrives=true"))
            .bearer_auth(token)
            .send()
            .await?;
        if response.status() != StatusCode::NOT_FOUND {
            response.error_for_status()?;
        }
        Ok(())
    }

    /// Returns the current access token, renewing it when it is about to expire. Concurrent callers wait for one renewal.
    async fn access_token(&self) -> Result<Option<String>, reqwest::Error> {
        let Some(credentials) = &self.credentials else {
            return Ok(None);
        };
        let mut current = self.token.lock().await;
        if let Some(token) = current.as_ref().filter(|token| token.expires_at > Instant::now()) {
            return Ok(Some(token.value.clone()));
        }
        let Some(refresh_token) = self.refresh_token().await else {
            return Ok(None);
        };
        let response: TokenResponse = self
            .outbound
            .post(TOKEN_URL)
            .form(&[
                ("client_id", credentials.client_id.as_str()),
                ("client_secret", credentials.client_secret.as_str()),
                ("refresh_token", refresh_token.as_str()),
                ("grant_type", "refresh_token"),
            ])
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        let lifetime = Duration::from_secs(response.expires_in).saturating_sub(TOKEN_EXPIRY_MARGIN);
        *current = Some(AccessToken {
            value: response.access_token.clone(),
            expires_at: Instant::now() + lifetime,
        });
        Ok(Some(response.access_token))
    }

    /// Finds the Google account that granted access to its drive, preferring that of an administrator.
    async fn refresh_token(&self) -> Option<String> {
        let found = sqlx::query_scalar!(
            r#"
            SELECT account.refresh_token AS "refresh_token!"
            FROM account
            JOIN user ON user.id = account.user_id
            WHERE account.provider_id = 'google' AND account.scope LIKE '%drive.file%' AND account.refresh_token IS NOT NULL
            ORDER BY user.role = 'admin' DESC, account.updated_at DESC
            LIMIT 1
            "#
        )
        .fetch_optional(&self.database)
        .await;
        found.unwrap_or_else(|error| {
            tracing::error!(%error, "the connected drive could not be looked up");
            None
        })
    }
}
