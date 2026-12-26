use std::{sync::Arc, time::Duration};

use axum::body::Bytes;
use futures_util::{StreamExt, stream};
use moka::future::Cache;
use reqwest::{
    Body, Method, Response, StatusCode,
    header::{CONTENT_LENGTH, CONTENT_TYPE},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::MySqlPool;
use tokio::{sync::Mutex, time::Instant};
use uuid::Uuid;

use crate::{
    auth::ProviderCredentials,
    error::{AppError, Result},
    google,
    outbound::{self, Outbound, SendError},
    spool::SpooledFile,
};

const FILES_URL: &str = "https://www.googleapis.com/drive/v3/files";
const UPLOAD_URL: &str = "https://www.googleapis.com/upload/drive/v3/files";
const FOLDER_TYPE: &str = "application/vnd.google-apps.folder";
const MAX_FOLDERS: u64 = 500;
const TOKEN_EXPIRY_MARGIN: Duration = Duration::from_mins(1);
/// Every upload depends on whether a drive is connected, which hardly ever changes.
const CONNECTION_LIFETIME: Duration = Duration::from_mins(1);
/// Files that arrive together share their folders. After that somebody may have put one in the trash, and with it what gets stored there.
const FOLDER_LIFETIME: Duration = Duration::from_mins(1);

/// The Google Drive of the administrator, where large files are kept.
#[derive(Clone)]
pub struct GoogleDrive {
    database: MySqlPool,
    outbound: Outbound,
    credentials: Option<Arc<ProviderCredentials>>,
    root_folder_id: Arc<str>,
    token: Arc<Mutex<Option<AccessToken>>>,
    connection: Cache<(), bool>,
    /// The numbers of folders by the paths from the root folder to them.
    folders: Cache<String, String>,
}

/// Why a file could not be stored. The answer of Google is kept, because its status alone tells little.
#[derive(Debug, thiserror::Error)]
pub enum DriveUploadError {
    #[error("no drive is connected")]
    NotConnected,
    #[error("a request to Google Drive failed: {0}")]
    Request(#[from] SendError),
    #[error("Google Drive answered {0}: {1}")]
    Status(StatusCode, String),
    #[error("Google Drive sent an unreadable answer: {0}")]
    Unreadable(#[from] serde_json::Error),
    /// Another file may have asked for the same folder.
    #[error("a folder could not be found: {0}")]
    Folder(Arc<DriveUploadError>),
}

impl From<reqwest::Error> for DriveUploadError {
    fn from(error: reqwest::Error) -> Self {
        Self::Request(error.into())
    }
}

/// What Google tells about a file or folder.
#[derive(Deserialize)]
struct FileId {
    id: String,
}

#[derive(Deserialize)]
struct FileList {
    files: Vec<FileId>,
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

/// Lists the folders on the way to one, such as `a` and `a/b` for `a/b`.
fn paths(path: &str) -> impl Iterator<Item = &str> {
    path.match_indices('/').map(|(end, _)| &path[..end]).chain([path])
}

async fn successful(response: Response) -> Result<Response, DriveUploadError> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    Err(DriveUploadError::Status(status, response.text().await.unwrap_or_default()))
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
            folders: Cache::builder().max_capacity(MAX_FOLDERS).time_to_live(FOLDER_LIFETIME).build(),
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

    /// Stores a file below the root folder, in folders like those of its key in object storage. Returns the number of the file.
    pub async fn upload(&self, key: &str, mime_type: &str, file: &SpooledFile) -> Result<String, DriveUploadError> {
        let token = self.access_token().await?.ok_or(DriveUploadError::NotConnected)?;
        let (path, name) = key.rsplit_once('/').unwrap_or_default();
        let folder = self.folder(&token, path).await?;
        let uploaded = self.upload_into(&token, &folder, name, mime_type, file).await;
        if uploaded.is_err() {
            // Somebody may have deleted the folders, so the next attempt looks for them again.
            for path in paths(path) {
                self.folders.invalidate(path).await;
            }
        }
        uploaded
    }

    /// Sends what a file is and its content in one request.
    async fn upload_into(
        &self,
        token: &str,
        folder: &str,
        name: &str,
        mime_type: &str,
        file: &SpooledFile,
    ) -> Result<String, DriveUploadError> {
        let boundary = Uuid::new_v4();
        let metadata = json!({ "name": name, "parents": [folder] });
        let start = format!(
            "--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{metadata}\r\n--{boundary}\r\nContent-Type: {mime_type}\r\n\r\n"
        );
        let end = format!("\r\n--{boundary}--");
        let length = file.size() + (start.len() + end.len()) as u64;
        let (content, progress) = file.stream();
        let edge = |text: String| stream::iter([Ok(Bytes::from(text))]);
        let request = self
            .outbound
            .request_to_send(
                Method::POST,
                format!("{UPLOAD_URL}?uploadType=multipart&fields=id&supportsAllDrives=true"),
            )
            .bearer_auth(token)
            .header(CONTENT_TYPE, format!("multipart/related; boundary={boundary}"))
            .header(CONTENT_LENGTH, length)
            .body(Body::wrap_stream(edge(start).chain(content).chain(edge(end))));
        match outbound::send(request, &progress).await? {
            (status, answer) if status.is_success() => Ok(serde_json::from_slice::<FileId>(&answer)?.id),
            (status, answer) => Err(DriveUploadError::Status(status, String::from_utf8_lossy(&answer).into_owned())),
        }
    }

    /// Finds the folder at a path below the root folder, or creates it.
    async fn folder(&self, token: &str, path: &str) -> Result<String, DriveUploadError> {
        let mut parent = self.root_folder_id.to_string();
        for path in paths(path) {
            let find = self.find_or_create_folder(token, &parent, path.rsplit('/').next().unwrap_or_default());
            // Files that arrive together must not create a folder twice.
            let found = self.folders.try_get_with_by_ref(path, find).await;
            parent = found.map_err(DriveUploadError::Folder)?;
        }
        Ok(parent)
    }

    async fn find_or_create_folder(&self, token: &str, parent: &str, name: &str) -> Result<String, DriveUploadError> {
        let quoted = |text: &str| text.replace('\\', "\\\\").replace('\'', "\\'");
        let query = format!(
            "'{}' in parents and name='{}' and mimeType='{FOLDER_TYPE}' and trashed=false",
            quoted(parent),
            quoted(name)
        );
        let search = self.outbound.get(FILES_URL).bearer_auth(token);
        let search = search.query(&[("q", query.as_str()), ("fields", "files(id)"), ("supportsAllDrives", "true")]);
        let found: FileList = successful(search.send().await?).await?.json().await?;
        if let Some(folder) = found.files.into_iter().next() {
            return Ok(folder.id);
        }
        let creation = self
            .outbound
            .post(format!("{FILES_URL}?supportsAllDrives=true"))
            .bearer_auth(token)
            .json(&json!({ "name": name, "mimeType": FOLDER_TYPE, "parents": [parent] }));
        Ok(successful(creation.send().await?).await?.json::<FileId>().await?.id)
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
