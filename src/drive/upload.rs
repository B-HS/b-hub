use base64::{Engine, prelude::BASE64_STANDARD};
use garde::Validate;
use image::{ImageFormat, ImageReader};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::{FromRow, QueryBuilder};
use std::io::Cursor;
use uuid::Uuid;

use super::{
    Drive,
    folder::check_place,
    kind,
    status::{REPLACEABLE, UploadStatus},
    tiers::{MAX_OBJECT_BYTES, Tiers, persist},
    usage::space,
};
use crate::{
    error::{AppError, ExistingFile, Result, is_duplicate},
    filename, image_type,
    time::Timestamp,
    token,
};

const THUMBNAIL_SIZE: u32 = 100;
const BLOCKED_MIME_TYPES: [&str; 11] = [
    "application/x-msdownload",
    "application/x-executable",
    "application/x-msdos-program",
    "application/x-sh",
    "application/x-bat",
    "application/x-csh",
    "text/html",
    "application/javascript",
    "application/x-msi",
    "application/hta",
    "application/x-ms-shortcut",
];
pub(super) const BLOCKED_EXTENSIONS: [&str; 17] = [
    "exe", "bat", "cmd", "scr", "msi", "pif", "vbs", "js", "ps1", "sh", "com", "jar", "dll", "wsf", "hta", "cpl", "reg",
];

/// A file that the browser is about to send to the upload server.
#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct NewUpload {
    #[garde(length(chars, min = 1, max = 255))]
    original_name: String,
    /// Empty when the browser does not know the type.
    #[garde(length(chars, max = 100))]
    mime_type: String,
    #[garde(range(min = 1))]
    size_bytes: i64,
    folder_id: Option<String>,
    #[serde(default)]
    #[garde(length(chars, max = 64))]
    file_hash: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreparedUpload {
    asset_id: i32,
    s3_key: String,
    upload_token: String,
    upload_status: UploadStatus,
    upload_url: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartedUpload {
    id: i32,
    upload_status: UploadStatus,
    s3_key: String,
}

/// Where the upload server stored a file. An empty list of tiers means that it could not.
#[derive(Default, Deserialize, Validate)]
#[serde(rename_all = "camelCase", default)]
#[garde(allow_unvalidated)]
pub struct CompletedUpload {
    pub upload_token: Option<String>,
    file_hash: Option<String>,
    storage_tiers: Option<String>,
    gdrive_file_id: Option<String>,
    local_path: Option<String>,
    thumbnail_base64: Option<String>,
    size_bytes: Option<i64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FinishedUpload {
    id: i32,
    upload_status: UploadStatus,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadedFile {
    id: i32,
    s3_key: String,
    original_name: String,
    mime_type: String,
    size_bytes: i64,
    folder_id: Option<String>,
    is_public: bool,
    storage_tiers: &'static str,
    upload_status: UploadStatus,
    url: String,
}

/// An upload that has not finished.
struct PendingUpload {
    id: i32,
    token: String,
    user_id: String,
    s3_key: String,
    mime_type: String,
    size_bytes: i64,
    status: UploadStatus,
}

/// A file with the same content as one that is about to be stored.
#[derive(FromRow)]
struct SameFile {
    id: i32,
    original_name: String,
    folder_id: Option<String>,
    s3_key: String,
    gdrive_file_id: Option<String>,
    is_replaceable: bool,
}

impl From<SameFile> for AppError {
    fn from(file: SameFile) -> Self {
        Self::DriveDuplicateFile(Some(ExistingFile {
            asset_id: file.id,
            original_name: file.original_name,
            folder_id: file.folder_id,
        }))
    }
}

fn check_type(name: &str, mime_type: &str) -> Result<()> {
    // Object storage takes the whole type as a header.
    let is_header = mime_type.chars().all(|char| matches!(char, ' '..='~'));
    let mime_type = mime_type.split(';').next().unwrap_or_default().trim().to_ascii_lowercase();
    let is_token = |part: &str| {
        part.starts_with(|char: char| char.is_ascii_alphanumeric())
            && part.chars().all(|char| char.is_ascii_alphanumeric() || "!#$&-^_.+".contains(char))
    };
    let is_mime_type = mime_type
        .split_once('/')
        .is_some_and(|(kind, subtype)| is_token(kind) && is_token(subtype));
    let extension = name.rsplit_once('.').map(|(_, extension)| extension.to_ascii_lowercase());
    let is_blocked = BLOCKED_MIME_TYPES.contains(&mime_type.as_str())
        || extension.is_some_and(|extension| BLOCKED_EXTENSIONS.contains(&extension.as_str()));
    if !is_header || !is_mime_type || is_blocked {
        return Err(AppError::DriveInvalidMimeType);
    }
    Ok(())
}

/// Shrinks an image to a small preview. Files that are no readable images have none.
fn thumbnail(content: &[u8]) -> Option<Vec<u8>> {
    let image = ImageReader::new(Cursor::new(content)).with_guessed_format().ok()?.decode().ok()?;
    let mut preview = Cursor::new(Vec::new());
    image
        .thumbnail(THUMBNAIL_SIZE, THUMBNAIL_SIZE)
        .to_rgba8()
        .write_to(&mut preview, ImageFormat::WebP)
        .ok()?;
    Some(preview.into_inner())
}

/// Creates a key that nobody can guess.
pub(super) fn new_key(user_id: &str, name: &str) -> String {
    format!("users/{user_id}/{}/{name}", Uuid::new_v4())
}

impl Drive {
    /// Reserves space for a file and permits the upload server to store it.
    pub async fn prepare_upload(&self, user_id: &str, upload: NewUpload) -> Result<PreparedUpload> {
        let name = filename::sanitize(&upload.original_name);
        let mime_type = if upload.mime_type.is_empty() {
            kind::type_of(&name).to_owned()
        } else {
            upload.mime_type
        };
        check_type(&name, &mime_type)?;
        if upload.size_bytes > self.max_file_bytes().await {
            return Err(AppError::DriveFileTooLarge);
        }
        check_place(&self.database, upload.folder_id.as_deref(), user_id).await?;
        if let Some(file) = self.same_file(user_id, &upload.file_hash).await? {
            self.replace_upload(file).await?;
        }

        let s3_key = new_key(user_id, &name);
        let upload_token = token::generate();
        let file_hash = if upload.file_hash.is_empty() {
            format!("pending_{}", Uuid::new_v4())
        } else {
            upload.file_hash
        };
        let mut transaction = self.begin_change(user_id).await?;
        let folder_id = check_place(&mut *transaction, upload.folder_id.as_deref(), user_id).await?;
        if !space(&mut *transaction, user_id, None).await?.has_room_for(upload.size_bytes) {
            return Err(AppError::DriveQuotaExceeded);
        }
        let inserted = sqlx::query!(
            "
            INSERT INTO cloud_assets (user_id, s3_key, original_name, mime_type, size_bytes, file_hash, folder_id, upload_status,
                                      upload_token, storage_tiers)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, '')
            ",
            user_id,
            s3_key,
            name,
            mime_type,
            upload.size_bytes,
            file_hash,
            folder_id,
            UploadStatus::Preparing,
            upload_token
        )
        .execute(&mut *transaction)
        .await;
        let inserted = match inserted {
            Ok(inserted) => inserted,
            Err(error) => {
                transaction.rollback().await?;
                return Err(self.explain_duplicate(error, user_id, &file_hash).await);
            }
        };
        transaction.commit().await?;
        Ok(PreparedUpload {
            asset_id: i32::try_from(inserted.last_insert_id()).expect("id is an INT column"),
            s3_key,
            upload_token,
            upload_status: UploadStatus::Preparing,
            upload_url: self.upload_url.as_deref().map(str::to_owned),
        })
    }

    pub async fn start_upload(&self, id: i32, token: &str) -> Result<StartedUpload> {
        let upload = self.pending_upload(id, token).await?;
        // Only one of several requests may begin, because each one that does stores the file.
        let started = sqlx::query!(
            "UPDATE cloud_assets SET upload_status = ?, updated_at = ? WHERE id = ? AND upload_token = ? AND upload_status = ?",
            UploadStatus::Uploading,
            Timestamp::now(),
            id,
            upload.token,
            UploadStatus::Preparing
        )
        .execute(&self.database)
        .await?;
        if started.rows_affected() == 0 {
            return Err(AppError::DriveUploadEventFailed);
        }
        Ok(StartedUpload {
            id,
            upload_status: UploadStatus::Uploading,
            s3_key: upload.s3_key,
        })
    }

    /// Lets the upload server access Google Drive while an upload is running.
    pub async fn upload_access(&self, id: i32, token: &str) -> Result<super::DriveAccess> {
        match self.pending_upload(id, token).await {
            Ok(upload) if matches!(upload.status, UploadStatus::Preparing | UploadStatus::Uploading) => self.google_drive.access().await,
            Ok(_) | Err(AppError::DriveAssetNotFound) => Err(AppError::Unauthorized),
            Err(error) => Err(error),
        }
    }

    /// Records where a file was stored. Files that turn out too large, already present or deleted meanwhile are deleted again,
    /// because the upload server does not ask a second time.
    pub async fn finish_upload(&self, id: i32, completed: CompletedUpload) -> Result<FinishedUpload> {
        let storage_tiers = completed.storage_tiers.unwrap_or_default();
        let google_drive_id = completed.gdrive_file_id.as_deref();
        let upload = match self.pending_upload(id, completed.upload_token.as_deref().unwrap_or_default()).await {
            Err(error @ (AppError::DriveAssetNotFound | AppError::Unauthorized)) => {
                self.discard_upload(id, None, google_drive_id).await?;
                return Err(error);
            }
            upload => upload?,
        };
        if !matches!(upload.status, UploadStatus::Preparing | UploadStatus::Uploading) {
            return Err(AppError::DriveUploadEventFailed);
        }
        if Tiers::parse(&storage_tiers).object_storage {
            let corrected = persist(|| self.storage.correct_type(&upload.s3_key, &upload.mime_type)).await;
            if let Err(error) = corrected {
                self.reject_upload(&upload, google_drive_id).await?;
                return Err(error.into());
            }
        }

        let upload_status = if storage_tiers.is_empty() {
            UploadStatus::Failed
        } else {
            UploadStatus::Ready
        };
        let size_bytes = completed.size_bytes.filter(|size| *size > 0).unwrap_or(upload.size_bytes);
        let mut transaction = self.begin_change(&upload.user_id).await?;
        // The space that was reserved for the file is given up after a day, so there may be too little even for the expected size.
        let needs_space = upload_status == UploadStatus::Ready || size_bytes != upload.size_bytes;
        if needs_space && !space(&mut *transaction, &upload.user_id, Some(id)).await?.has_room_for(size_bytes) {
            transaction.rollback().await?;
            self.reject_upload(&upload, google_drive_id).await?;
            return Err(AppError::DriveQuotaExceeded);
        }

        let thumbnail = completed.thumbnail_base64.and_then(|image| BASE64_STANDARD.decode(image).ok());
        let file_hash = completed.file_hash.filter(|hash| !hash.is_empty());
        let updated = sqlx::query!(
            "
            UPDATE cloud_assets
            SET upload_status = ?, upload_token = NULL, storage_tiers = ?, gdrive_file_id = ?, local_path = ?, thumbnail_blob = ?,
                size_bytes = ?, file_hash = COALESCE(?, file_hash), updated_at = ?
            WHERE id = ? AND upload_token = ?
            ",
            upload_status,
            storage_tiers,
            google_drive_id,
            completed.local_path,
            thumbnail,
            size_bytes,
            file_hash,
            Timestamp::now(),
            id,
            upload.token
        )
        .execute(&mut *transaction)
        .await;
        match updated {
            Ok(updated) if updated.rows_affected() > 0 => {
                transaction.commit().await?;
                Ok(FinishedUpload { id, upload_status })
            }
            // The upload was finished, given up or deleted a moment ago.
            Ok(_) => {
                transaction.rollback().await?;
                self.discard_upload(id, Some(&upload.s3_key), google_drive_id).await?;
                Err(AppError::DriveUploadEventFailed)
            }
            Err(error) => {
                transaction.rollback().await?;
                if is_duplicate(&error) {
                    self.reject_upload(&upload, google_drive_id).await?;
                }
                Err(self
                    .explain_duplicate(error, &upload.user_id, file_hash.as_deref().unwrap_or_default())
                    .await)
            }
        }
    }

    /// Stores a small file that was sent to this server directly.
    pub async fn upload(
        &self,
        user_id: &str,
        name: &str,
        mime_type: String,
        folder_id: Option<String>,
        content: axum::body::Bytes,
    ) -> Result<UploadedFile> {
        let size_bytes = i64::try_from(content.len()).expect("content fits into memory");
        if size_bytes > MAX_OBJECT_BYTES {
            return Err(AppError::DriveFileTooLarge);
        }
        let name = filename::sanitize(name);
        check_type(&name, &mime_type)?;
        if !image_type::matches(&content, &mime_type) {
            return Err(AppError::DriveInvalidMimeType);
        }
        let file_hash = hex::encode(Sha256::digest(&content));
        check_place(&self.database, folder_id.as_deref(), user_id).await?;
        if let Some(file) = self.same_file(user_id, &file_hash).await? {
            return Err(file.into());
        }
        if !space(&self.database, user_id, None).await?.has_room_for(size_bytes) {
            return Err(AppError::DriveQuotaExceeded);
        }

        let preview = if mime_type.starts_with("image/") {
            let content = content.clone();
            tokio::task::spawn_blocking(move || thumbnail(&content)).await.unwrap_or_default()
        } else {
            None
        };
        let s3_key = new_key(user_id, &name);
        let url = self.storage.upload(&s3_key, content, &mime_type).await?;
        let recorded = async {
            let mut transaction = self.begin_change(user_id).await?;
            let folder_id = check_place(&mut *transaction, folder_id.as_deref(), user_id).await?;
            // Other files may have taken up the space while this one was stored.
            if !space(&mut *transaction, user_id, None).await?.has_room_for(size_bytes) {
                return Err(AppError::DriveQuotaExceeded);
            }
            let inserted = sqlx::query!(
                "
                INSERT INTO cloud_assets (user_id, s3_key, original_name, mime_type, size_bytes, file_hash, folder_id, thumbnail_blob,
                                          upload_status, storage_tiers)
                VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 'L1')
                ",
                user_id,
                s3_key,
                name,
                mime_type,
                size_bytes,
                file_hash,
                folder_id,
                preview,
                UploadStatus::Ready
            )
            .execute(&mut *transaction)
            .await;
            match inserted {
                Ok(inserted) => {
                    transaction.commit().await?;
                    Ok((inserted.last_insert_id(), folder_id))
                }
                Err(error) => {
                    transaction.rollback().await?;
                    Err(self.explain_duplicate(error, user_id, &file_hash).await)
                }
            }
        };
        let (id, folder_id) = match recorded.await {
            Ok(recorded) => recorded,
            Err(error) => {
                self.storage.delete_quietly(&s3_key).await;
                return Err(error);
            }
        };
        Ok(UploadedFile {
            id: i32::try_from(id).expect("id is an INT column"),
            s3_key,
            original_name: name,
            mime_type,
            size_bytes,
            folder_id,
            is_public: false,
            storage_tiers: "L1",
            upload_status: UploadStatus::Ready,
            url,
        })
    }

    async fn reject_upload(&self, upload: &PendingUpload, google_drive_id: Option<&str>) -> Result<()> {
        let id = upload.id;
        tracing::warn!(id, user_id = upload.user_id, "an upload was rejected after it was stored");
        // What cannot be deleted now is deleted with the record.
        sqlx::query!(
            "
            UPDATE cloud_assets
            SET upload_status = ?, upload_token = NULL, storage_tiers = '', gdrive_file_id = ?, updated_at = ?
            WHERE id = ? AND upload_token = ?
            ",
            UploadStatus::Failed,
            google_drive_id,
            Timestamp::now(),
            id,
            upload.token
        )
        .execute(&self.database)
        .await?;
        self.discard_upload(id, Some(&upload.s3_key), google_drive_id).await
    }

    /// Deletes what the upload server has stored for an upload that cannot finish any more, unless another request has finished it.
    /// Without a record, only the caller can know the key in object storage.
    async fn discard_upload(&self, id: i32, s3_key: Option<&str>, google_drive_id: Option<&str>) -> Result<()> {
        let record = sqlx::query!(
            r#"
            SELECT s3_key, upload_token IS NULL AND upload_status != 'ready' AS "is_given_up!: bool"
            FROM cloud_assets
            WHERE id = ?
            "#,
            id
        )
        .fetch_optional(&self.database)
        .await?;
        let s3_key = record
            .as_ref()
            .map_or(s3_key, |record| record.is_given_up.then_some(&record.s3_key));
        let is_in_use = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM cloud_assets WHERE gdrive_file_id = ? AND upload_status = 'ready') AS "is_in_use: bool""#,
            google_drive_id
        )
        .fetch_one(&self.database)
        .await?;
        let google_drive_id = google_drive_id.filter(|_| !is_in_use);

        let Some(s3_key) = s3_key else {
            self.delete_from_google_drive(google_drive_id).await;
            return Ok(());
        };
        if self.delete_stored(s3_key, google_drive_id).await.is_ok() {
            sqlx::query!("DELETE FROM cloud_assets WHERE id = ? AND upload_status = 'deleted'", id)
                .execute(&self.database)
                .await?;
        }
        Ok(())
    }

    async fn pending_upload(&self, id: i32, token: &str) -> Result<PendingUpload> {
        let row = sqlx::query!(
            r#"
            SELECT user_id, s3_key, mime_type, size_bytes, upload_token, upload_status AS "status: UploadStatus"
            FROM cloud_assets
            WHERE id = ? AND upload_status != 'deleted'
            "#,
            id
        )
        .fetch_optional(&self.database)
        .await?
        .ok_or(AppError::DriveAssetNotFound)?;
        let current = row.upload_token.unwrap_or_default();
        if !token::is_same_secret(token, &current) {
            return Err(AppError::Unauthorized);
        }
        Ok(PendingUpload {
            id,
            token: current,
            user_id: row.user_id,
            s3_key: row.s3_key,
            mime_type: row.mime_type,
            size_bytes: row.size_bytes,
            status: row.status,
        })
    }

    /// Finds the file of a user that has the same content. Without a hash nothing is known about the content.
    async fn same_file(&self, user_id: &str, file_hash: &str) -> Result<Option<SameFile>> {
        if file_hash.is_empty() {
            return Ok(None);
        }
        let mut query = QueryBuilder::new("SELECT id, original_name, folder_id, s3_key, gdrive_file_id, ");
        query
            .push(REPLACEABLE)
            .push(" AS is_replaceable FROM cloud_assets WHERE user_id = ")
            .push_bind(user_id)
            .push(" AND file_hash = ")
            .push_bind(file_hash);
        Ok(query.build_query_as().fetch_optional(&self.database).await?)
    }

    /// Makes way for a file by deleting an earlier upload of it, unless that has finished or is still running.
    async fn replace_upload(&self, file: SameFile) -> Result<()> {
        if !file.is_replaceable {
            return Err(file.into());
        }
        let mut query = QueryBuilder::new("DELETE FROM cloud_assets WHERE id = ");
        query.push_bind(file.id).push(" AND ").push(REPLACEABLE);
        if query.build().execute(&self.database).await?.rows_affected() == 0 {
            return Err(file.into());
        }
        drop(self.delete_stored(&file.s3_key, file.gdrive_file_id.as_deref()).await);
        Ok(())
    }

    /// Tells which file is there already when a file could not be stored because of that.
    async fn explain_duplicate(&self, error: sqlx::Error, user_id: &str, file_hash: &str) -> AppError {
        if !is_duplicate(&error) {
            return error.into();
        }
        match self.same_file(user_id, file_hash).await {
            Ok(Some(file)) => file.into(),
            Ok(None) => AppError::DriveDuplicateFile(None),
            Err(error) => error,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_dangerous_files() {
        for (name, mime_type) in [
            ("a.exe", "application/octet-stream"),
            ("A.JS", "text/plain"),
            ("a.html", "text/html; charset=utf-8"),
            ("a", ""),
            ("a", "image"),
            ("a", "image/"),
            ("a", "text/plain; charset=한글"),
            ("a", "text/plain\r\n"),
        ] {
            assert!(check_type(name, mime_type).is_err(), "{name} {mime_type}");
        }
        assert!(check_type("보고서.pdf", "application/pdf").is_ok());
        assert!(check_type("a.b.svg", "image/svg+xml").is_ok());
    }

    #[test]
    fn shrinks_images() {
        let mut png = Cursor::new(Vec::new());
        image::RgbaImage::new(300, 150).write_to(&mut png, ImageFormat::Png).unwrap();
        let preview = image::load_from_memory(&thumbnail(png.get_ref()).unwrap()).unwrap();
        assert_eq!((preview.width(), preview.height()), (100, 50));
        assert_eq!(thumbnail(b"no image"), None);
    }
}
