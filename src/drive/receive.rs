//! Takes files from browsers and stores them in object storage and on Google Drive, which a server of its own did before.

use std::time::Duration;

use base64::{Engine, prelude::BASE64_STANDARD};
use tokio::time::{Instant, sleep, sleep_until};

use super::{
    CompletedUpload, Drive,
    status::UploadStatus,
    tiers::{MAX_OBJECT_BYTES, Tiers},
    upload::PendingUpload,
};
use crate::{
    domain::Domain,
    error::{AppError, Result},
    heavy::{self, Busy, Lane},
    picture,
    spool::SpooledFile,
};

/// How often a place to store a file is tried.
const ATTEMPTS: usize = 2;
/// Larger pictures get no preview.
const MAX_PREVIEWED_BYTES: u64 = 20 * 1024 * 1024;
const PICTURE_TYPES: &str = "image/";
/// How long a preview may wait for its turn.
const PREVIEW_PATIENCE: Duration = Duration::from_secs(30);
/// How often the outcome is written down when the database fails. Nobody would know of the stored file otherwise.
const RECORD_ATTEMPTS: usize = 3;
const RECORD_PAUSE: Duration = Duration::from_secs(1);
/// How long files are still stored after the server was asked to stop. This has to leave time to write down what became of them,
/// before the server ends anyway.
const LAST_CHANCE: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 35 });

impl Drive {
    /// The largest file that may be sent here.
    pub fn max_upload_bytes(&self) -> u64 {
        self.max_upload_bytes.unsigned_abs()
    }

    /// Whether somebody is about to send a file whose size is between these. Nothing else needs to be let in, because whoever sends a
    /// file proves only at the end of the request that they may.
    pub async fn expects_upload(&self, min_bytes: u64, max_bytes: u64) -> Result<bool> {
        let is_expected = sqlx::query_scalar!(
            r#"
            SELECT EXISTS (
                SELECT 1 FROM cloud_assets
                WHERE upload_status = 'preparing' AND upload_token IS NOT NULL AND size_bytes BETWEEN ? AND ?
            ) AS "is_expected: bool"
            "#,
            min_bytes,
            max_bytes
        );
        Ok(is_expected.fetch_one(&self.database).await?)
    }

    /// Checks whether somebody may send a file now, without changing anything.
    pub async fn check_upload(&self, id: i32, s3_key: &str, token: &str) -> Result<()> {
        self.expected_upload(id, s3_key, token).await.map(drop)
    }

    async fn expected_upload(&self, id: i32, s3_key: &str, token: &str) -> Result<PendingUpload> {
        let upload = match self.pending_upload(id, token).await {
            Err(AppError::DriveAssetNotFound) => return Err(AppError::Unauthorized),
            upload => upload?,
        };
        if upload.status == UploadStatus::Preparing && upload.s3_key == s3_key {
            Ok(upload)
        } else {
            Err(AppError::Unauthorized)
        }
    }

    /// Stores a file that has arrived, even when whoever has sent it goes away. Returns where it is, which may be nowhere.
    pub async fn receive_upload(&self, id: i32, s3_key: &str, token: &str, file: SpooledFile) -> Result<Tiers> {
        let upload = self.expected_upload(id, s3_key, token).await?;
        let drive = self.clone();
        let storing = async move { drive.store_upload(upload, file).await };
        self.background.complete("storing a file", storing).await
    }

    async fn store_upload(&self, upload: PendingUpload, file: SpooledFile) -> Result<Tiers> {
        if file.size() != upload.size_bytes.unsigned_abs() {
            tracing::warn!(id = upload.id, size = file.size(), "a file has another size than was announced");
            self.finish_upload(upload.id, CompletedUpload::of_nothing(&upload.token)).await?;
            return Err(AppError::invalid("the file has another size than was announced"));
        }
        self.start_upload(upload.id, &upload.token).await?;

        let preview = self.preview(&upload, &file).await;
        let google_drive_id = self.unless_closing(self.store_on_google_drive(&upload, &file)).await.flatten();
        let has_object = file.size() <= MAX_OBJECT_BYTES.unsigned_abs()
            && self.unless_closing(self.store_object(&upload, &file)).await.unwrap_or_default();
        let tiers = Tiers {
            object_storage: has_object,
            google_drive: google_drive_id.is_some(),
        };
        let completed = CompletedUpload {
            storage_tiers: Some(tiers.to_string()),
            gdrive_file_id: google_drive_id,
            thumbnail_base64: preview.map(|preview| BASE64_STANDARD.encode(preview)),
            size_bytes: Some(upload.size_bytes),
            file_hash: Some(file.hash().to_owned()),
            ..CompletedUpload::of_nothing(&upload.token)
        };
        self.record_upload(upload.id, completed).await?;
        Ok(tiers)
    }

    async fn record_upload(&self, id: i32, completed: CompletedUpload) -> Result<()> {
        for _ in 1..RECORD_ATTEMPTS {
            match self.finish_upload(id, completed.clone()).await {
                Err(AppError::InternalError(error)) => tracing::warn!(%error, id, "the outcome of an upload could not be written down yet"),
                finished => return finished.map(drop),
            }
            sleep(RECORD_PAUSE).await;
        }
        self.finish_upload(id, completed).await.map(drop)
    }

    /// Google Drive keeps every file. Without it, only object storage does.
    async fn store_on_google_drive(&self, upload: &PendingUpload, file: &SpooledFile) -> Option<String> {
        if !self.google_drive.is_connected().await {
            return None;
        }
        for attempt in 1..=ATTEMPTS {
            match self.google_drive.upload(&upload.s3_key, &upload.mime_type, file).await {
                Ok(id) => return Some(id),
                Err(error) => tracing::warn!(%error, attempt, id = upload.id, "a file could not be stored on Google Drive"),
            }
        }
        None
    }

    async fn store_object(&self, upload: &PendingUpload, file: &SpooledFile) -> bool {
        for attempt in 1..=ATTEMPTS {
            match self.storage.upload_file(&upload.s3_key, file, &upload.mime_type).await {
                Ok(()) => return true,
                Err(error) => tracing::warn!(%error, attempt, id = upload.id, "a file could not be stored in object storage"),
            }
        }
        false
    }

    async fn preview(&self, upload: &PendingUpload, file: &SpooledFile) -> Option<Vec<u8>> {
        if !upload.mime_type.starts_with(PICTURE_TYPES) || file.size() > MAX_PREVIEWED_BYTES {
            return None;
        }
        let deadline = Instant::now() + PREVIEW_PATIENCE;
        loop {
            let file = file.clone();
            let draw = move || picture::preview(&file.read().ok()?).ok();
            match heavy::run(Domain::Drive, Lane::Large, draw).await {
                Err(Busy) if Instant::now() < deadline => {}
                preview => return preview.ok().flatten(),
            }
        }
    }

    /// Gives up on work when the server is about to end, so that there is time to write that down. The same file can be sent again
    /// right away then, instead of only after a day.
    async fn unless_closing<T>(&self, work: impl Future<Output = T>) -> Option<T> {
        let closing = async { sleep_until(self.background.closed_at().await + LAST_CHANCE).await };
        tokio::select! {
            result = work => Some(result),
            () = closing => {
                tracing::warn!("storing a file was cut off, because the server ends");
                None
            }
        }
    }
}
