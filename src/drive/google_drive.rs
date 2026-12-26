use std::{sync::Arc, time::Duration};

use moka::future::Cache;
use reqwest::{Method, Response, StatusCode};
use serde::{Deserialize, Serialize};
use sqlx::MySqlPool;
use tokio::{sync::Mutex, time::Instant};

use crate::{
    auth::ProviderCredentials,
    error::{AppError, Result},
    google,
    outbound::Outbound,
};

const FILES_URL: &str = "https://www.googleapis.com/drive/v3/files";
const TOKEN_EXPIRY_MARGIN: Duration = Duration::from_mins(1);
/// Every upload depends on whether a drive is connected, which hardly ever changes.
const CONNECTION_LIFETIME: Duration = Duration::from_mins(1);

/// The Google Drive of the administrator, where large files are kept.
#[derive(Clone)]
pub struct GoogleDrive {
    database: MySqlPool,
    outbound: Outbound,
    credentials: Option<Arc<ProviderCredentials>>,
    root_folder_id: Arc<str>,
    token: Arc<Mutex<Option<AccessToken>>>,
    connection: Cache<(), bool>,
}

struct AccessToken {
    value: String,
    expires_at: Instant,
}

/// Google writes sizes as text, and has none for its own documents.
#[derive(Deserialize)]
struct FileMetadata {
    size: Option<String>,
    trashed: bool,
}

fn download_failed(error: &reqwest::Error) -> AppError {
    tracing::error!(%error, "Google Drive did not send a file");
    AppError::DriveL3DownloadFailed
}

/// What the upload server needs to store a file on Google Drive itself.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DriveAccess {
    access_token: String,
    root_folder_id: String,
}

impl GoogleDrive {
    pub fn new(database: MySqlPool, outbound: Outbound, credentials: Option<ProviderCredentials>, root_folder_id: String) -> Self {
        Self {
            database,
            outbound,
            credentials: credentials.map(Arc::new),
            root_folder_id: root_folder_id.into(),
            token: Arc::default(),
            connection: Cache::builder().max_capacity(1).time_to_live(CONNECTION_LIFETIME).build(),
        }
    }

    pub async fn is_connected(&self) -> bool {
        let find = async { self.refresh_token().await.is_some() };
        self.credentials.is_some() && self.connection.get_with((), find).await
    }

    /// Makes sure that files can be read. Returns `false` when no drive is connected.
    pub async fn is_readable(&self) -> Result<bool> {
        let token = self.access_token().await.map_err(|error| download_failed(&error))?;
        Ok(token.is_some())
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
        let Some(token) = self.access_token().await.map_err(|error| download_failed(&error))? else {
            return Ok(None);
        };
        let response = self
            .outbound
            .request_patiently(Method::GET, format!("{FILES_URL}/{id}?alt=media&supportsAllDrives=true"))
            .bearer_auth(token)
            .send()
            .await
            .and_then(Response::error_for_status)
            .map_err(|error| download_failed(&error))?;
        Ok(Some(response))
    }

    /// Whether the drive has a file of this size, which is not in the trash. Fails when that cannot be found out.
    pub async fn has(&self, id: &str, size_bytes: i64) -> Result<bool> {
        let token = self.access_token().await.map_err(|error| download_failed(&error))?;
        let token = token.ok_or(AppError::ServiceNotConfigured)?;
        let request = self
            .outbound
            .request(Method::GET, format!("{FILES_URL}/{id}?fields=size,trashed&supportsAllDrives=true"))
            .bearer_auth(token);
        let find = async {
            let response = request.send().await?;
            if response.status() == StatusCode::NOT_FOUND {
                return Ok(None);
            }
            response.error_for_status()?.json::<FileMetadata>().await.map(Some)
        };
        let metadata = find.await.map_err(|error| download_failed(&error))?;
        Ok(metadata.is_some_and(|file| !file.trashed && file.size.and_then(|size| size.parse().ok()) == Some(size_bytes)))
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
        let renewal = google::renew(&self.outbound, credentials, &refresh_token).await?;
        let lifetime = Duration::from_secs(renewal.expires_in.into()).saturating_sub(TOKEN_EXPIRY_MARGIN);
        *current = Some(AccessToken {
            value: renewal.access_token.clone(),
            expires_at: Instant::now() + lifetime,
        });
        Ok(Some(renewal.access_token))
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
