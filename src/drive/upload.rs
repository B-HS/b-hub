use base64::{Engine, prelude::BASE64_STANDARD};
use garde::Validate;
use image::{ImageFormat, ImageReader};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::Cursor;
use uuid::Uuid;

use super::{Drive, is_duplicate, tiers::Tiers};
use crate::{
    error::{AppError, Result},
    filename,
    time::Timestamp,
    token,
};

const THUMBNAIL_SIZE: u32 = 100;
const MAX_FILE_BYTES: usize = 100 * 1024 * 1024;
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
const BLOCKED_EXTENSIONS: [&str; 11] = ["exe", "bat", "cmd", "scr", "msi", "pif", "vbs", "js", "ps1", "sh", "com"];
/// How files of these types begin.
const SIGNATURES: [(&str, &[u8]); 4] = [
    ("image/jpeg", &[0xff, 0xd8, 0xff]),
    ("image/png", &[0x89, b'P', b'N', b'G']),
    ("image/gif", b"GIF8"),
    ("image/webp", b"RIFF"),
];

/// How far the upload of a file has come.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
enum UploadStatus {
    Preparing,
    Uploading,
    Ready,
    Failed,
}

/// A file that the browser is about to send to the upload server.
#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct NewUpload {
    #[garde(length(chars, min = 1, max = 255))]
    original_name: String,
    #[garde(length(chars, min = 1, max = 100))]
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

/// An upload that has not finished, together with the space its owner has.
struct PendingUpload {
    user_id: String,
    s3_key: String,
    size_bytes: i64,
    status: UploadStatus,
    quota: i64,
    used: i64,
}

/// What decides whether a user may store another file.
struct Allowance {
    quota: i64,
    used: i64,
    has_folder: bool,
    duplicate_id: Option<i32>,
    duplicate_status: Option<UploadStatus>,
    duplicate_size: Option<i64>,
}

fn check_type(name: &str, mime_type: &str) -> Result<()> {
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
    if !is_mime_type || is_blocked {
        return Err(AppError::DriveInvalidMimeType);
    }
    Ok(())
}

fn check_content(content: &[u8], mime_type: &str) -> Result<()> {
    match SIGNATURES.iter().find(|(known, _)| *known == mime_type) {
        Some((_, signature)) if !content.starts_with(signature) => Err(AppError::DriveInvalidMimeType),
        _ => Ok(()),
    }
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

fn new_key(user_id: &str, id: Uuid, name: &str) -> String {
    format!("users/{user_id}/{id}/{name}")
}

impl Drive {
    /// Reserves space for a file and permits the upload server to store it.
    pub async fn prepare_upload(&self, user_id: &str, upload: NewUpload) -> Result<PreparedUpload> {
        let name = filename::sanitize(&upload.original_name);
        check_type(&name, &upload.mime_type)?;
        let mut allowance = self.allowance(user_id, upload.folder_id.as_deref(), &upload.file_hash).await?;
        if let Some((id, status)) = allowance.duplicate_id.zip(allowance.duplicate_status) {
            if !matches!(status, UploadStatus::Preparing | UploadStatus::Failed) {
                return Err(AppError::DriveDuplicateFile);
            }
            sqlx::query!("DELETE FROM cloud_assets WHERE id = ?", id)
                .execute(&self.database)
                .await?;
            allowance.used -= allowance.duplicate_size.unwrap_or_default();
        }
        if allowance.used + upload.size_bytes > allowance.quota {
            return Err(AppError::DriveQuotaExceeded);
        }

        let id = Uuid::new_v4();
        let s3_key = new_key(user_id, id, &name);
        let upload_token = token::generate();
        let file_hash = if upload.file_hash.is_empty() {
            format!("pending_{id}")
        } else {
            upload.file_hash
        };
        let inserted = sqlx::query!(
            "
            INSERT INTO cloud_assets (user_id, s3_key, original_name, mime_type, size_bytes, file_hash, folder_id, upload_status,
                                      upload_token, storage_tiers)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, '')
            ",
            user_id,
            s3_key,
            name,
            upload.mime_type,
            upload.size_bytes,
            file_hash,
            upload.folder_id,
            UploadStatus::Preparing,
            upload_token
        )
        .execute(&self.database)
        .await
        .map_err(|error| {
            if is_duplicate(&error) {
                AppError::DriveDuplicateFile
            } else {
                error.into()
            }
        })?;
        Ok(PreparedUpload {
            asset_id: i32::try_from(inserted.last_insert_id()).expect("id is an INT column"),
            s3_key,
            upload_token,
            upload_status: UploadStatus::Preparing,
        })
    }

    pub async fn start_upload(&self, id: i32, token: &str) -> Result<StartedUpload> {
        let upload = self.pending_upload(id, token).await?;
        if upload.status != UploadStatus::Preparing {
            return Err(AppError::DriveUploadEventFailed);
        }
        sqlx::query!(
            "UPDATE cloud_assets SET upload_status = ?, updated_at = ? WHERE id = ?",
            UploadStatus::Uploading,
            Timestamp::now(),
            id
        )
        .execute(&self.database)
        .await?;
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

    /// Records where a file was stored. Files that turn out too large or already present are deleted again.
    pub async fn finish_upload(&self, id: i32, completed: CompletedUpload) -> Result<FinishedUpload> {
        let upload = self
            .pending_upload(id, completed.upload_token.as_deref().unwrap_or_default())
            .await?;
        if !matches!(upload.status, UploadStatus::Preparing | UploadStatus::Uploading) {
            return Err(AppError::DriveUploadEventFailed);
        }
        let storage_tiers = completed.storage_tiers.unwrap_or_default();
        let tiers = Tiers::parse(&storage_tiers);
        let google_drive_id = completed.gdrive_file_id.as_deref();

        let size_bytes = completed.size_bytes.filter(|size| *size > 0).unwrap_or(upload.size_bytes);
        if size_bytes != upload.size_bytes && upload.used - upload.size_bytes + size_bytes > upload.quota {
            self.reject_upload(id, &upload, tiers, google_drive_id).await?;
            return Err(AppError::DriveQuotaExceeded);
        }

        let upload_status = if storage_tiers.is_empty() {
            UploadStatus::Failed
        } else {
            UploadStatus::Ready
        };
        let thumbnail = completed.thumbnail_base64.and_then(|image| BASE64_STANDARD.decode(image).ok());
        let updated = sqlx::query!(
            "
            UPDATE cloud_assets
            SET upload_status = ?, upload_token = NULL, storage_tiers = ?, gdrive_file_id = ?, local_path = ?, thumbnail_blob = ?,
                size_bytes = ?, file_hash = COALESCE(?, file_hash), updated_at = ?
            WHERE id = ?
            ",
            upload_status,
            storage_tiers,
            google_drive_id,
            completed.local_path,
            thumbnail,
            size_bytes,
            completed.file_hash.filter(|hash| !hash.is_empty()),
            Timestamp::now(),
            id
        )
        .execute(&self.database)
        .await;
        match updated {
            Ok(_) => Ok(FinishedUpload { id, upload_status }),
            Err(error) if is_duplicate(&error) => {
                self.reject_upload(id, &upload, tiers, google_drive_id).await?;
                Err(AppError::DriveDuplicateFile)
            }
            Err(error) => Err(error.into()),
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
        if content.len() > MAX_FILE_BYTES {
            return Err(AppError::DriveFileTooLarge);
        }
        let name = filename::sanitize(name);
        check_type(&name, &mime_type)?;
        check_content(&content, &mime_type)?;
        let file_hash = hex::encode(Sha256::digest(&content));
        let allowance = self.allowance(user_id, folder_id.as_deref(), &file_hash).await?;
        if allowance.duplicate_id.is_some() {
            return Err(AppError::DriveDuplicateFile);
        }
        let size_bytes = i64::try_from(content.len()).expect("the length is limited");
        if allowance.used + size_bytes > allowance.quota {
            return Err(AppError::DriveQuotaExceeded);
        }

        let preview = if mime_type.starts_with("image/") {
            let content = content.clone();
            tokio::task::spawn_blocking(move || thumbnail(&content)).await.unwrap_or_default()
        } else {
            None
        };
        let s3_key = new_key(user_id, Uuid::new_v4(), &name);
        let url = self.storage.upload(&s3_key, content, &mime_type).await?;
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
        .execute(&self.database)
        .await;
        let inserted = match inserted {
            Ok(inserted) => inserted,
            Err(error) => {
                self.delete_stored(&s3_key, Tiers::parse("L1"), None).await;
                return Err(if is_duplicate(&error) {
                    AppError::DriveDuplicateFile
                } else {
                    error.into()
                });
            }
        };
        Ok(UploadedFile {
            id: i32::try_from(inserted.last_insert_id()).expect("id is an INT column"),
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

    async fn reject_upload(&self, id: i32, upload: &PendingUpload, tiers: Tiers, google_drive_id: Option<&str>) -> Result<()> {
        tracing::warn!(id, user_id = upload.user_id, "an upload was rejected after it was stored");
        sqlx::query!(
            "UPDATE cloud_assets SET upload_status = ?, upload_token = NULL, storage_tiers = '', updated_at = ? WHERE id = ?",
            UploadStatus::Failed,
            Timestamp::now(),
            id
        )
        .execute(&self.database)
        .await?;
        self.delete_stored(&upload.s3_key, tiers, google_drive_id).await;
        Ok(())
    }

    async fn pending_upload(&self, id: i32, token: &str) -> Result<PendingUpload> {
        let row = sqlx::query!(
            r#"
            SELECT asset.user_id, asset.s3_key, asset.size_bytes, asset.upload_token, asset.upload_status AS "status: UploadStatus",
                   user.storage_quota_bytes AS "quota!",
                   (SELECT CAST(COALESCE(SUM(size_bytes), 0) AS SIGNED) FROM cloud_assets WHERE user_id = user.id) AS "used!: i64"
            FROM cloud_assets AS asset
            JOIN user ON user.id = asset.user_id
            WHERE asset.id = ?
            "#,
            id
        )
        .fetch_optional(&self.database)
        .await?
        .ok_or(AppError::DriveAssetNotFound)?;
        if !token::is_same_secret(token, row.upload_token.as_deref().unwrap_or_default()) {
            return Err(AppError::Unauthorized);
        }
        Ok(PendingUpload {
            user_id: row.user_id,
            s3_key: row.s3_key,
            size_bytes: row.size_bytes,
            status: row.status,
            quota: row.quota,
            used: row.used,
        })
    }

    async fn allowance(&self, user_id: &str, folder_id: Option<&str>, file_hash: &str) -> Result<Allowance> {
        let allowance = sqlx::query_as!(
            Allowance,
            r#"
            SELECT user.storage_quota_bytes AS "quota!",
                   (SELECT CAST(COALESCE(SUM(size_bytes), 0) AS SIGNED) FROM cloud_assets WHERE user_id = user.id) AS "used!: i64",
                   (? IS NULL OR EXISTS (SELECT 1 FROM drive_folders WHERE id = ? AND user_id = user.id)) AS "has_folder!: bool",
                   duplicate.id AS "duplicate_id?", duplicate.upload_status AS "duplicate_status?: UploadStatus",
                   duplicate.size_bytes AS "duplicate_size?"
            FROM user
            LEFT JOIN cloud_assets AS duplicate ON duplicate.user_id = user.id AND duplicate.file_hash = ? AND ? != ''
            WHERE user.id = ?
            "#,
            folder_id,
            folder_id,
            file_hash,
            file_hash,
            user_id
        )
        .fetch_one(&self.database)
        .await?;
        if !allowance.has_folder {
            return Err(AppError::DriveFolderNotFound);
        }
        Ok(allowance)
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
        ] {
            assert!(check_type(name, mime_type).is_err(), "{name} {mime_type}");
        }
        assert!(check_type("보고서.pdf", "application/pdf").is_ok());
        assert!(check_type("a.b.svg", "image/svg+xml").is_ok());
    }

    #[test]
    fn compares_images_with_their_type() {
        assert!(check_content(b"\xff\xd8\xff\xe0", "image/jpeg").is_ok());
        assert!(check_content(b"GIF89a", "image/png").is_err());
        assert!(check_content(b"anything", "application/pdf").is_ok());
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
