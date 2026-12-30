use std::time::Duration;

use axum::{body::Bytes, http::StatusCode};
use chrono::{Datelike, TimeDelta};
use serde::Serialize;
use sqlx::{query, query_scalar};
use strum::{EnumString, IntoStaticStr};
use tokio::time::{sleep, timeout};
use uuid::Uuid;

use super::{
    Result, Trip, TripError,
    input::{Checked, Issue},
};
use crate::{
    image_header::ImageFormat,
    outbound::Outbound,
    storage::{Storage, StorageConfig, StorageError},
    time::Timestamp,
};

pub const MAX_PICTURE_BYTES: usize = 3 * 1024 * 1024;
pub const TOO_LARGE: Issue = Issue("validation.uploadTooLarge");
pub const EMPTY: Issue = Issue("validation.uploadEmpty");
const MISMATCH: Issue = Issue("validation.uploadContentMismatch");
const UNSUPPORTED: Issue = Issue("validation.uploadUnsupportedType");
/// How many pixels a picture may have once it is decoded, all frames together.
const MAX_PIXELS: u64 = 50_000_000;
const MAX_PER_HOUR: i64 = 30;

const FORMATS: [ImageFormat; 5] = [
    ImageFormat::Jpeg,
    ImageFormat::Png,
    ImageFormat::Webp,
    ImageFormat::Gif,
    ImageFormat::Avif,
];

/// How long storing a picture may take, with all attempts.
const STORING_LIMIT: Duration = Duration::from_secs(10);
/// How long deleting one may take. Others wait for its record meanwhile, and give up after five seconds.
const DELETING_LIMIT: Duration = Duration::from_secs(4);
const MAX_ATTEMPTS: u32 = 3;
const PAUSE: Duration = Duration::from_millis(50);

/// What a picture is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, EnumString, IntoStaticStr, sqlx::Type)]
#[strum(serialize_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
pub enum PictureKind {
    Booking,
    Avatar,
    Banner,
    Post,
}

/// A file that a visitor sends.
#[derive(Debug)]
pub struct NewPicture {
    pub kind: PictureKind,
    /// What the browser takes the file for.
    pub declared_type: String,
    pub content: Bytes,
}

#[derive(Debug, Serialize)]
pub struct SavedPicture {
    id: String,
    url: String,
}

/// Where the pictures are, which is not where the hub keeps its files.
pub struct PictureStorageConfig {
    pub storage: StorageConfig,
    pub public_url: String,
}

pub struct PictureStorage(Storage);

#[derive(Debug, thiserror::Error)]
pub enum PictureStorageError {
    #[error(transparent)]
    Failed(#[from] StorageError),
    #[error("object storage did not answer in time")]
    TimedOut,
}

impl PictureStorage {
    pub fn new(config: PictureStorageConfig, outbound: Outbound) -> Self {
        Self(Storage::new(Some(config.storage), config.public_url, outbound))
    }

    /// The address below which everybody finds the pictures.
    pub fn base_url(&self) -> String {
        self.0.public_url("").trim_end_matches('/').to_owned()
    }

    /// Stores a picture and returns its public address.
    async fn store(&self, key: &str, content: &Bytes, format: ImageFormat) -> Result<String, PictureStorageError> {
        persist(STORING_LIMIT, || self.0.upload(key, content.clone(), format.mime_type())).await
    }

    /// Deletes a picture. One that is not there anymore is fine as well.
    pub async fn delete(&self, key: &str) -> Result<(), PictureStorageError> {
        match persist(DELETING_LIMIT, || self.0.delete(key)).await {
            Err(PictureStorageError::Failed(StorageError::Status(StatusCode::NOT_FOUND))) => Ok(()),
            outcome => outcome,
        }
    }
}

/// Asks the storage again when it may only be busy.
async fn persist<T, F>(limit: Duration, send: impl Fn() -> F) -> Result<T, PictureStorageError>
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
    timeout(limit, attempts).await.unwrap_or(Err(PictureStorageError::TimedOut))
}

fn is_temporary(error: &StorageError) -> bool {
    match error {
        StorageError::Request(_) => true,
        StorageError::Status(status) => status.is_server_error() || *status == StatusCode::TOO_MANY_REQUESTS,
        _ => false,
    }
}

impl NewPicture {
    /// Reads from the file itself what it is. It has to be what the browser says.
    fn check(&self) -> Checked<ImageFormat> {
        if self.content.is_empty() {
            return Err(EMPTY);
        }
        if self.content.len() > MAX_PICTURE_BYTES {
            return Err(TOO_LARGE);
        }
        if !FORMATS.iter().any(|format| format.mime_type() == self.declared_type) {
            return Err(UNSUPPORTED);
        }
        let format = ImageFormat::detect(&self.content).filter(|format| format.mime_type() == self.declared_type);
        let format = format.ok_or(MISMATCH)?;
        if format.measure(&self.content).ok_or(MISMATCH)?.pixels() > MAX_PIXELS {
            return Err(Issue("validation.uploadTooManyPixels"));
        }
        Ok(format)
    }
}

/// Names a file. The year is that of Korea.
fn create_key(kind: PictureKind, format: ImageFormat, now: Timestamp) -> String {
    let (kind, year): (&str, _) = (kind.into(), now.in_seoul().year());
    format!("uploads/{kind}/{year}/{}.{}", Uuid::new_v4(), format.extension())
}

impl Trip {
    /// The address below which everybody finds the pictures. There is none when nobody can upload any.
    pub fn picture_base_url(&self) -> Option<String> {
        self.pictures.as_deref().map(PictureStorage::base_url)
    }

    /// Refuses pictures before anybody reads them when there is nowhere to store them.
    pub fn require_picture_storage(&self) -> Result<&PictureStorage> {
        self.pictures.as_deref().ok_or_else(TripError::uploads_not_configured)
    }

    /// Checks a picture, stores it and records whose it is. This goes on when the visitor leaves, so that no file stays without a record.
    pub async fn save_picture(&self, owner_id: String, new: NewPicture) -> Result<SavedPicture> {
        let trip = self.clone();
        let save = async move { trip.store_picture(&owner_id, &new).await };
        self.services.background.complete("trip upload", save).await
    }

    async fn store_picture(&self, owner_id: &str, new: &NewPicture) -> Result<SavedPicture> {
        let storage = self.require_picture_storage()?;
        let format = new.check()?;
        let now = Timestamp::now();
        let recent = query_scalar!(
            "SELECT COUNT(*) FROM trip_upload WHERE owner_id = ? AND created_at >= ?",
            owner_id,
            now - TimeDelta::hours(1)
        );
        if recent.fetch_one(self.database()).await? >= MAX_PER_HOUR {
            return Err(TripError::too_many_uploads());
        }
        let (id, key) = (Uuid::new_v4().to_string(), create_key(new.kind, format, now));
        let url = match storage.store(&key, &new.content, format).await {
            Ok(url) => url,
            Err(error) => {
                tracing::warn!(%error, "a picture could not be stored");
                return Err(TripError::storage_unavailable());
            }
        };
        let recorded = query!(
            "INSERT INTO trip_upload (id, owner_id, kind, `key`, url, mime, size, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            id,
            owner_id,
            new.kind,
            key,
            url,
            format.mime_type(),
            i32::try_from(new.content.len()).unwrap_or(i32::MAX),
            now
        )
        .execute(self.database())
        .await;
        if let Err(error) = recorded {
            if let Err(error) = storage.delete(&key).await {
                tracing::warn!(%error, key, "a picture without a record could not be deleted");
            }
            return Err(error.into());
        }
        Ok(SavedPicture { id, url })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::assert_agreed;

    #[test]
    fn keeps_to_the_limits_that_the_sites_know() {
        assert_agreed("trip.pictureBytes", MAX_PICTURE_BYTES);
        assert_agreed("trip.picturePixels", MAX_PIXELS);
    }
}
