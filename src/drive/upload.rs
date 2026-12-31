use axum::body::Bytes;
use garde::Validate;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::{FromRow, QueryBuilder};
use uuid::Uuid;

use super::{
    Drive,
    folder::check_place,
    kind,
    receive::draw_preview,
    status::{Purpose, REPLACEABLE, UploadStatus},
    tiers::{MAX_OBJECT_BYTES, Tiers, persist},
    usage::space,
};
use crate::{
    error::{AppError, ExistingFile, Result, is_duplicate},
    filename, image_type, program_file,
    time::Timestamp,
    token,
};

pub(super) const PUBLIC_FILES: &str = "files/";
const MAX_ENDING: usize = 10;

/// A file that the browser is about to send.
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

impl NewUpload {
    pub fn of_memo(original_name: String, mime_type: String, size_bytes: i64, file_hash: String) -> Self {
        Self {
            original_name,
            mime_type,
            size_bytes,
            folder_id: None,
            file_hash,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreparedUpload {
    pub asset_id: i32,
    s3_key: String,
    upload_token: String,
    upload_status: UploadStatus,
    upload_url: String,
}

/// What has to happen before a memo can show a file.
pub enum MemoUpload {
    /// The browser sends it.
    New(PreparedUpload),
    /// It is there already.
    Known(i32),
}

/// Where a file was stored. The default is nowhere.
#[derive(Clone, Default)]
pub(super) struct StoredUpload {
    pub tiers: Tiers,
    pub google_drive_id: Option<String>,
    pub preview: Option<Vec<u8>>,
    /// Missing when the file was not even read.
    pub file_hash: Option<String>,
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
pub(super) struct PendingUpload {
    pub id: i32,
    pub token: String,
    user_id: String,
    pub s3_key: String,
    pub mime_type: String,
    pub size_bytes: i64,
    pub status: UploadStatus,
    purpose: Purpose,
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
    let is_blocked = program_file::has_type(&mime_type) || program_file::has_name(name);
    if !is_header || !is_mime_type || is_blocked {
        return Err(AppError::DriveInvalidMimeType);
    }
    Ok(())
}

/// Whether the drive takes a file, going by what its sender says of it.
pub fn is_accepted(name: &str, mime_type: &str) -> bool {
    let name = filename::sanitize(name);
    check_type(&name, kind::known_type(&name, mime_type)).is_ok()
}

/// Creates a key that nobody can guess.
pub fn new_key(user_id: &str, name: &str) -> String {
    format!("users/{user_id}/{}/{name}", Uuid::new_v4())
}

/// Creates a key for a file that everybody may open. It says neither whose the file is nor what it is called.
pub fn new_public_key(name: &str) -> String {
    let id = Uuid::new_v4();
    let ending = name.rsplit_once('.').map(|(_, ending)| ending.to_ascii_lowercase());
    let ending =
        ending.filter(|ending| (1..=MAX_ENDING).contains(&ending.len()) && ending.bytes().all(|byte| byte.is_ascii_alphanumeric()));
    ending.map_or_else(|| format!("{PUBLIC_FILES}{id}"), |ending| format!("{PUBLIC_FILES}{id}.{ending}"))
}

impl Drive {
    /// Reserves space for a file and permits to send it.
    pub async fn prepare_upload(&self, user_id: &str, upload: NewUpload) -> Result<PreparedUpload> {
        self.prepare(user_id, upload, Purpose::Drive).await
    }

    /// Does the same for a file of a memo. If the user has put the same file into another memo, nobody has to send it again.
    pub async fn prepare_memo_file(&self, user_id: &str, upload: NewUpload) -> Result<MemoUpload> {
        match self.prepare(user_id, upload, Purpose::Memo).await {
            Ok(prepared) => Ok(MemoUpload::New(prepared)),
            Err(AppError::DriveDuplicateFile(Some(file))) => Ok(MemoUpload::Known(file.asset_id)),
            Err(error) => Err(error),
        }
    }

    async fn prepare(&self, user_id: &str, upload: NewUpload, purpose: Purpose) -> Result<PreparedUpload> {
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
        if let Some(file) = self.same_file(user_id, purpose, &upload.file_hash).await? {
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
                                      upload_token, storage_tiers, purpose)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, '', ?)
            ",
            user_id,
            s3_key,
            name,
            mime_type,
            upload.size_bytes,
            file_hash,
            folder_id,
            UploadStatus::Preparing,
            upload_token,
            purpose
        )
        .execute(&mut *transaction)
        .await;
        let inserted = match inserted {
            Ok(inserted) => inserted,
            Err(error) => {
                transaction.rollback().await?;
                return Err(self.explain_duplicate(error, user_id, purpose, &file_hash).await);
            }
        };
        transaction.commit().await?;
        Ok(PreparedUpload {
            asset_id: i32::try_from(inserted.last_insert_id()).expect("id is an INT column"),
            s3_key,
            upload_token,
            upload_status: UploadStatus::Preparing,
            upload_url: self.upload_url.to_string(),
        })
    }

    pub(super) async fn start_upload(&self, upload: &PendingUpload) -> Result<()> {
        // Only one of several requests may begin, because each one that does stores the file.
        let started = sqlx::query!(
            "UPDATE cloud_assets SET upload_status = ?, updated_at = ? WHERE id = ? AND upload_token = ? AND upload_status = ?",
            UploadStatus::Uploading,
            Timestamp::now(),
            upload.id,
            upload.token,
            UploadStatus::Preparing
        )
        .execute(&self.database)
        .await?;
        if started.rows_affected() == 0 {
            return Err(AppError::DriveUploadEventFailed);
        }
        Ok(())
    }

    /// Records where a file was stored. Files that turn out already present or deleted meanwhile, or that have no room any more, are
    /// deleted again, because nobody sends them a second time.
    pub(super) async fn finish_upload(&self, id: i32, token: &str, stored: &StoredUpload) -> Result<()> {
        let google_drive_id = stored.google_drive_id.as_deref();
        let upload = match self.pending_upload(id, token).await {
            Err(error @ (AppError::DriveAssetNotFound | AppError::Unauthorized)) => {
                self.discard_upload(id, None, google_drive_id).await?;
                return Err(error);
            }
            upload => upload?,
        };
        if !matches!(upload.status, UploadStatus::Preparing | UploadStatus::Uploading) {
            return Err(AppError::DriveUploadEventFailed);
        }
        if stored.tiers.object_storage {
            let corrected = persist(|| self.storage.correct_type(&upload.s3_key, &upload.mime_type)).await;
            if let Err(error) = corrected {
                self.reject_upload(&upload, google_drive_id).await?;
                return Err(error.into());
            }
        }

        let is_stored = stored.tiers != Tiers::default();
        let upload_status = if is_stored { UploadStatus::Ready } else { UploadStatus::Failed };
        let mut transaction = self.begin_change(&upload.user_id).await?;
        // The space that was reserved for the file is given up after a day.
        if is_stored
            && !space(&mut *transaction, &upload.user_id, Some(id))
                .await?
                .has_room_for(upload.size_bytes)
        {
            transaction.rollback().await?;
            self.reject_upload(&upload, google_drive_id).await?;
            return Err(AppError::DriveQuotaExceeded);
        }

        let updated = sqlx::query!(
            "
            UPDATE cloud_assets
            SET upload_status = ?, upload_token = NULL, storage_tiers = ?, gdrive_file_id = ?, thumbnail_blob = ?,
                file_hash = COALESCE(?, file_hash), updated_at = ?
            WHERE id = ? AND upload_token = ?
            ",
            upload_status,
            stored.tiers.to_string(),
            google_drive_id,
            stored.preview,
            stored.file_hash,
            Timestamp::now(),
            id,
            upload.token
        )
        .execute(&mut *transaction)
        .await;
        match updated {
            Ok(updated) if updated.rows_affected() > 0 => {
                transaction.commit().await?;
                Ok(())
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
                    .explain_duplicate(
                        error,
                        &upload.user_id,
                        upload.purpose,
                        stored.file_hash.as_deref().unwrap_or_default(),
                    )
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
        content: Bytes,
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
        if let Some(file) = self.same_file(user_id, Purpose::Drive, &file_hash).await? {
            return Err(file.into());
        }
        if !space(&self.database, user_id, None).await?.has_room_for(size_bytes) {
            return Err(AppError::DriveQuotaExceeded);
        }

        let preview = {
            let content = content.clone();
            draw_preview(&mime_type, size_bytes.unsigned_abs(), move || Some(content.clone())).await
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
                    Err(self.explain_duplicate(error, user_id, Purpose::Drive, &file_hash).await)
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

    /// Puts a file into a folder that somebody else has sent to the user, as with a mail. If the user has the same file already,
    /// wherever that is, it is not stored again. Returns its id either way.
    pub async fn keep(&self, user_id: &str, folder_id: String, name: &str, mime_type: &str, content: Bytes) -> Result<i32> {
        let mime_type = image_type::actual(&content, kind::known_type(name, mime_type)).to_owned();
        match self.upload(user_id, name, mime_type, Some(folder_id), content).await {
            Ok(file) => Ok(file.id),
            Err(AppError::DriveDuplicateFile(Some(file))) if self.is_ready(file.asset_id).await? => Ok(file.asset_id),
            Err(error) => Err(error),
        }
    }

    async fn is_ready(&self, id: i32) -> sqlx::Result<bool> {
        sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM cloud_assets WHERE id = ? AND upload_status = 'ready') AS "is_ready: bool""#,
            id
        )
        .fetch_one(&self.database)
        .await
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

    /// Deletes what was stored for an upload that cannot finish any more, unless another request has finished it.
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

    pub(super) async fn pending_upload(&self, id: i32, token: &str) -> Result<PendingUpload> {
        let row = sqlx::query!(
            r#"
            SELECT user_id, s3_key, mime_type, size_bytes, upload_token, upload_status AS "status: UploadStatus",
                   purpose AS "purpose: Purpose"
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
            purpose: row.purpose,
        })
    }

    /// Finds the file of a user that has the same content. Without a hash nothing is known about the content.
    async fn same_file(&self, user_id: &str, purpose: Purpose, file_hash: &str) -> Result<Option<SameFile>> {
        if file_hash.is_empty() {
            return Ok(None);
        }
        let mut query = QueryBuilder::new("SELECT id, original_name, folder_id, s3_key, gdrive_file_id, ");
        query
            .push(REPLACEABLE)
            .push(" AS is_replaceable FROM cloud_assets WHERE user_id = ")
            .push_bind(user_id)
            .push(" AND purpose = ")
            .push_bind(purpose)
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
    async fn explain_duplicate(&self, error: sqlx::Error, user_id: &str, purpose: Purpose, file_hash: &str) -> AppError {
        if !is_duplicate(&error) {
            return error.into();
        }
        match self.same_file(user_id, purpose, file_hash).await {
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
}
