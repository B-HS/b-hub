//! The pictures that people upload, for their profile or for a post. Posts have the addresses in their text, so those never change.

use std::time::Duration;

use axum::{body::Bytes, http::StatusCode};
use chrono::TimeDelta;
use reqwest::Response;
use serde::Serialize;
use sqlx::MySqlConnection;
use strum::{EnumString, IntoStaticStr};
use tokio::{
    sync::OwnedSemaphorePermit,
    time::{sleep, timeout},
};
use uuid::Uuid;

use super::{
    Iidx,
    error::{IidxError, Result},
};
use crate::{error::is_missing_parent, heavy::Busy, image_header::ImageFormat, storage::StorageError, time::Timestamp};

/// Where the pages find a file, in front of its key.
pub const FILE_PATH: &str = "/api/files/";
const MAX_AVATAR_BYTES: usize = 2 * 1024 * 1024;
const MAX_BOARD_BYTES: usize = 4 * 1024 * 1024;
/// The form around a file is a little larger than the file.
pub const MAX_UPLOAD_BYTES: usize = MAX_BOARD_BYTES + 64 * 1024;
const MAX_PER_HOUR: i64 = 30;
const ID_LENGTH: usize = 36;
/// Each of them is kept in memory until it is stored.
pub const MAX_CONCURRENT_UPLOADS: usize = 8;

/// How long the storage may take until it begins to answer, with all attempts.
const PATIENCE: Duration = Duration::from_secs(10);
const MAX_ATTEMPTS: u32 = 3;
const PAUSE: Duration = Duration::from_millis(50);

const AVATAR_FORMATS: &[ImageFormat] = &[ImageFormat::Jpeg, ImageFormat::Png, ImageFormat::Webp];
const BOARD_FORMATS: &[ImageFormat] = &[ImageFormat::Jpeg, ImageFormat::Png, ImageFormat::Webp, ImageFormat::Gif];

/// What a file is for. Its key begins with this.
#[derive(Clone, Copy, Debug, PartialEq, Eq, EnumString, IntoStaticStr, sqlx::Type)]
#[strum(serialize_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
pub enum Purpose {
    Avatar,
    Board,
}

/// A file that somebody sends. What the browser takes it for does not matter.
#[derive(Debug)]
pub struct Upload {
    pub purpose: Purpose,
    pub content: Bytes,
}

#[derive(Debug, Serialize)]
pub struct UploadedFile {
    /// The key.
    id: String,
    url: String,
}

#[derive(Debug, thiserror::Error)]
pub enum FileStorageError {
    #[error(transparent)]
    Failed(#[from] StorageError),
    #[error("object storage did not answer in time")]
    TimedOut,
}

impl From<FileStorageError> for IidxError {
    fn from(error: FileStorageError) -> Self {
        Self::FileStorageUnavailable(Some(error.into()))
    }
}

impl Purpose {
    const fn max_bytes(self) -> usize {
        match self {
            Self::Avatar => MAX_AVATAR_BYTES,
            Self::Board => MAX_BOARD_BYTES,
        }
    }

    const fn formats(self) -> &'static [ImageFormat] {
        match self {
            Self::Avatar => AVATAR_FORMATS,
            Self::Board => BOARD_FORMATS,
        }
    }
}

impl Upload {
    /// Reads from the file itself what it is.
    fn check(&self) -> Result<ImageFormat> {
        if self.content.is_empty() {
            return Err(IidxError::UnsupportedPicture);
        }
        if self.content.len() > self.purpose.max_bytes() {
            return Err(IidxError::FileTooLarge);
        }
        let format = ImageFormat::detect(&self.content).filter(|format| self.purpose.formats().contains(format));
        format.ok_or(IidxError::UnsupportedPicture)
    }
}

/// Reads what a key says about its file. There is nothing when no file can have the key.
pub fn read_key(key: &str) -> Option<(Purpose, ImageFormat)> {
    let (purpose, name) = key.split_once('/')?;
    let (id, extension) = name.split_once('.')?;
    let is_id = id.len() == ID_LENGTH && id.bytes().all(|letter| matches!(letter, b'0'..=b'9' | b'a'..=b'f' | b'-'));
    let format = BOARD_FORMATS.iter().find(|format| format.extension() == extension)?;
    is_id.then_some((purpose.parse().ok()?, *format))
}

/// The address of a file on the site.
pub fn file_url(key: &str) -> String {
    format!("{FILE_PATH}{key}")
}

/// Asks the storage again when it may only be busy.
async fn persist<T, F>(send: impl Fn() -> F) -> Result<T, FileStorageError>
where
    F: Future<Output = Result<T, StorageError>>,
{
    let attempts = async {
        let mut attempt = 1;
        loop {
            match send().await {
                Err(error) if attempt < MAX_ATTEMPTS && is_temporary(&error) => sleep(PAUSE * attempt).await,
                outcome => return Ok(outcome?),
            }
            attempt += 1;
        }
    };
    timeout(PATIENCE, attempts).await.unwrap_or(Err(FileStorageError::TimedOut))
}

fn is_temporary(error: &StorageError) -> bool {
    match error {
        StorageError::Request(_) => true,
        StorageError::Status(status) => status.is_server_error() || *status == StatusCode::TOO_MANY_REQUESTS,
        _ => false,
    }
}

/// Whether somebody uploaded a file themselves, and for this.
pub async fn is_own_file(connection: &mut MySqlConnection, owner_id: &str, key: &str, purpose: Purpose) -> sqlx::Result<bool> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM iidx_file WHERE `key` = ? AND owner_id = ? AND purpose = ?) AS "is_own!: bool""#,
        key,
        owner_id,
        purpose
    )
    .fetch_one(connection)
    .await
}

impl Iidx {
    /// Refuses files before anybody reads them when there is nowhere to store them.
    pub fn require_file_storage(&self) -> Result<()> {
        match self.storage.bucket_name() {
            Some(_) => Ok(()),
            None => Err(IidxError::FileStorageUnavailable(None)),
        }
    }

    /// Opens a file for reading. Its content still has to arrive.
    pub async fn open_file(&self, key: &str) -> Result<Response> {
        self.require_file_storage()?;
        persist(|| self.storage.open(key)).await?.ok_or(IidxError::FileNotFound)
    }

    /// Waits until there is room for another file. Nothing of it may be read before.
    pub async fn upload_turn(&self) -> Result<OwnedSemaphorePermit> {
        let turn = timeout(PATIENCE, self.uploads.clone().acquire_owned()).await;
        Ok(turn.map_err(|_| Busy)?.expect("nothing closes this"))
    }

    /// Checks a file, stores it and records whose it is. This goes on when the visitor leaves, so that no file stays without a record.
    /// The turn lasts until then.
    pub async fn save_file(&self, owner_id: String, upload: Upload, turn: OwnedSemaphorePermit) -> Result<UploadedFile> {
        let iidx = self.clone();
        let save = async move {
            let stored = iidx.store_file(&owner_id, &upload).await;
            drop((upload, turn));
            stored
        };
        self.services.background.complete("iidx upload", save).await
    }

    async fn store_file(&self, owner_id: &str, upload: &Upload) -> Result<UploadedFile> {
        let format = upload.check()?;
        let now = Timestamp::now();
        let recent = sqlx::query_scalar!(
            "SELECT COUNT(*) FROM iidx_file WHERE owner_id = ? AND created_at >= ?",
            owner_id,
            now - TimeDelta::hours(1)
        );
        if recent.fetch_one(&self.services.database).await? >= MAX_PER_HOUR {
            return Err(IidxError::TooManyUploads);
        }
        let purpose: &str = upload.purpose.into();
        let key = format!("{purpose}/{}.{}", Uuid::new_v4(), format.extension());
        persist(|| self.storage.upload(&key, upload.content.clone(), format.mime_type())).await?;
        let recorded = sqlx::query!(
            "INSERT INTO iidx_file (`key`, owner_id, purpose, content_type, size, created_at) VALUES (?, ?, ?, ?, ?, ?)",
            key,
            owner_id,
            upload.purpose,
            format.mime_type(),
            i32::try_from(upload.content.len()).unwrap_or(i32::MAX),
            now
        );
        if let Err(error) = recorded.execute(&self.services.database).await {
            if let Err(error) = self.delete_stored(&key).await {
                tracing::warn!(%error, key, "a file without a record could not be deleted");
            }
            return Err(if is_missing_parent(&error) {
                IidxError::AuthRequired
            } else {
                error.into()
            });
        }
        Ok(UploadedFile {
            url: file_url(&key),
            id: key,
        })
    }

    /// Deletes a file that its owner no longer shows. When the storage fails the record stays, so that somebody can still find the file.
    pub(super) async fn discard_file(&self, owner_id: String, key: String) {
        let iidx = self.clone();
        let discard = async move {
            if let Err(error) = iidx.try_discard(&owner_id, &key).await {
                tracing::warn!(error = %error, code = error.code(), key, "a file that nobody shows could not be deleted");
            }
        };
        self.services.background.complete("iidx file", discard).await;
    }

    async fn try_discard(&self, owner_id: &str, key: &str) -> Result<()> {
        let is_known = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM iidx_file WHERE `key` = ? AND owner_id = ?) AS "is_known!: bool""#,
            key,
            owner_id
        );
        if !is_known.fetch_one(&self.services.database).await? {
            return Ok(());
        }
        self.delete_stored(key).await?;
        sqlx::query!("DELETE FROM iidx_file WHERE `key` = ? AND owner_id = ?", key, owner_id)
            .execute(&self.services.database)
            .await?;
        Ok(())
    }

    /// One that is not there anymore is fine as well.
    pub(super) async fn delete_stored(&self, key: &str) -> Result<(), FileStorageError> {
        match persist(|| self.storage.delete(key)).await {
            Err(FileStorageError::Failed(StorageError::Status(StatusCode::NOT_FOUND))) => Ok(()),
            outcome => outcome,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        golden,
        iidx::testing::{FakeStorage, IidxServer, OWNER, Request},
        testing::assert_agreed,
    };

    #[test]
    fn knows_the_keys_of_the_original() {
        for (input, output) in golden::cases(include_str!("../../tools/compare/golden/iidx/file-key.json")) {
            assert_eq!(output, read_key(input.as_str().unwrap()).is_some(), "{input}");
        }
    }

    #[tokio::test]
    async fn only_some_files_arrive_at_once() {
        let storage = FakeStorage::default();
        let server = IidxServer::start_with("iidx_files_turns", Some(storage.start().await)).await;
        let uploads = &server.iidx().uploads;
        let upload = Request::post("/uploads")
            .form(&[("file", Some("a.gif"), b"GIF89arest"), ("purpose", None, b"board")])
            .on_page()
            .session("hub-owner");

        let others = u32::try_from(MAX_CONCURRENT_UPLOADS).unwrap();
        let others = uploads.clone().acquire_many_owned(others).await.unwrap();
        let answer = server.send(&upload).await;
        assert_eq!((answer.status, storage.stored().len()), (503, 0));
        drop(others);

        // A file keeps its turn until it is recorded, which has to wait for the account here.
        let mut transaction = server.database().begin().await.unwrap();
        let locked = sqlx::query_scalar!("SELECT id FROM iidx_account WHERE id = ? FOR UPDATE", OWNER);
        locked.fetch_one(&mut *transaction).await.unwrap();
        let watch = async {
            while storage.stored().is_empty() {
                sleep(Duration::from_millis(10)).await;
            }
            assert_eq!(uploads.available_permits(), MAX_CONCURRENT_UPLOADS - 1);
            transaction.rollback().await.unwrap();
        };
        let (answer, ()) = tokio::join!(server.send(&upload), watch);
        assert_eq!((answer.status, uploads.available_permits()), (200, MAX_CONCURRENT_UPLOADS));
        server.stop().await;
    }

    #[test]
    fn keeps_to_the_limits_that_the_sites_know() {
        assert_agreed("iidx.avatarBytes", MAX_AVATAR_BYTES);
        assert_agreed("iidx.boardImageBytes", MAX_BOARD_BYTES);
    }
}
