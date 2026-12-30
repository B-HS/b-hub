//! Whether everybody who knows the address of a file can open it.
//!
//! Object storage serves every file to whoever knows its key. So public files have to be there, and files that are no longer
//! public move to a key that nobody has seen.

use std::time::Duration;

use axum::body::Bytes;
use tokio::time::Instant;

use super::{
    Drive,
    asset::URL_LIFETIME,
    status::Purpose,
    tiers::{GOOGLE_DRIVE, MAX_OBJECT_BYTES, StoredFile, Tiers, select_stored},
    upload::new_public_key,
};
use crate::{
    error::{AppError, Result, is_duplicate},
    time::Timestamp,
};

/// Clients get no answer after five minutes, so files that take longer to copy are given up before.
const TIME_LIMIT: Duration = Duration::from_mins(4);
const PUBLISHED: &str = "공개 전환";
const SHOWN: &str = "배포한 메모";
const COPIED: &str = "블로그로 보내기";
/// How the hash of a public copy begins, so that it is not taken for the file that it was made of.
const PUBLIC_COPY: &str = "public_";
const MAX_HASH_CHARS: usize = 64;

impl Drive {
    pub(super) fn visibility_deadline() -> Instant {
        Instant::now() + TIME_LIMIT
    }

    /// Makes a file public or private. This goes on when the client disconnects, because a file must not stay open halfway.
    pub(super) async fn change_visibility(&self, id: i32, user_id: &str, is_public: bool, deadline: Instant) -> Result<()> {
        let (drive, user_id) = (self.clone(), user_id.to_owned());
        let change = async move {
            // Another request may move or delete the file meanwhile. Then nothing is stored, and the file is looked at again.
            loop {
                let file = drive.stored_file(id, &user_id).await?;
                let is_settled = if is_public {
                    drive.publish(&file, deadline).await?
                } else {
                    drive.hide(&file).await?
                };
                if is_settled {
                    return Ok(());
                }
            }
        };
        self.background.complete("visibility of a file", change).await
    }

    /// Where the content of a file is for a few minutes, for people without an account. What is only in the slower storage is brought back
    /// first.
    pub async fn shown_address(&self, id: i32, user_id: &str) -> Result<String> {
        let file = self.file_at_hand(id, user_id, SHOWN).await.map_err(|error| match error {
            AppError::DriveFileTooLarge => AppError::DriveAssetNotFound,
            error => error,
        })?;
        self.record_access(id);
        Ok(self.storage.temporary_url(&file.s3_key, URL_LIFETIME)?.into())
    }

    /// Reads a small file into memory.
    pub async fn content(&self, id: i32, user_id: &str) -> Result<Bytes> {
        let file = self.file_at_hand(id, user_id, COPIED).await?;
        self.storage.read(&file.s3_key).await?.ok_or(AppError::DriveAssetNotFound)
    }

    /// Finds a file in object storage. What is only in the slower storage is brought back first.
    async fn file_at_hand(&self, id: i32, user_id: &str, reason: &str) -> Result<StoredFile> {
        let file = self.stored_file(id, user_id).await?;
        if Tiers::parse(&file.storage_tiers).object_storage {
            return Ok(file);
        }
        if file.size_bytes > MAX_OBJECT_BYTES {
            return Err(AppError::DriveFileTooLarge);
        }
        if !self.promote(&file, reason, Self::visibility_deadline()).await? {
            return Err(AppError::DriveAssetNotFound);
        }
        self.stored_file(id, user_id).await
    }

    /// Puts a copy of a file of a memo where everybody can open it, and returns its address. The file itself stays closed. There is
    /// only one such copy of the same content, however often this is asked for.
    pub async fn public_copy(&self, id: i32, user_id: &str) -> Result<String> {
        let (drive, user_id) = (self.clone(), user_id.to_owned());
        let copy = async move { drive.copy_for_everybody(id, &user_id).await };
        self.background.complete("public copy of a file", copy).await
    }

    async fn copy_for_everybody(&self, id: i32, user_id: &str) -> Result<String> {
        let source = sqlx::query!(
            "SELECT file_hash, original_name FROM cloud_assets WHERE id = ? AND user_id = ? AND upload_status = 'ready'",
            id,
            user_id
        );
        let source = source.fetch_optional(&self.database).await?.ok_or(AppError::DriveAssetNotFound)?;
        // The hash of the content is taken by the file itself.
        let mark: String = PUBLIC_COPY.chars().chain(source.file_hash.chars()).take(MAX_HASH_CHARS).collect();
        if let Some(address) = self.address_of_copy(user_id, &mark).await? {
            return Ok(address);
        }
        let file = self.file_at_hand(id, user_id, COPIED).await?;
        let s3_key = new_public_key(&source.original_name);
        let copied = self
            .storage
            .copy_named(&file.s3_key, &s3_key, &file.mime_type, &source.original_name);
        if !copied.await? {
            return Err(AppError::DriveAssetNotFound);
        }
        let recorded = sqlx::query!(
            "INSERT INTO cloud_assets (user_id, s3_key, original_name, mime_type, size_bytes, file_hash, upload_status, storage_tiers,
                                       purpose, is_public)
             VALUES (?, ?, ?, ?, ?, ?, 'ready', 'L1', ?, TRUE)",
            user_id,
            s3_key,
            source.original_name,
            file.mime_type,
            file.size_bytes,
            mark,
            Purpose::Blog
        )
        .execute(&self.database)
        .await;
        let Err(error) = recorded else {
            return Ok(self.storage.public_url(&s3_key));
        };
        self.storage.delete_quietly(&s3_key).await;
        if is_duplicate(&error)
            && let Some(address) = self.address_of_copy(user_id, &mark).await?
        {
            return Ok(address);
        }
        Err(error.into())
    }

    async fn address_of_copy(&self, user_id: &str, mark: &str) -> sqlx::Result<Option<String>> {
        let key = sqlx::query_scalar!(
            "SELECT s3_key FROM cloud_assets WHERE user_id = ? AND purpose = ? AND file_hash = ? AND is_public = TRUE",
            user_id,
            Purpose::Blog,
            mark
        );
        let key = key.fetch_optional(&self.database).await?;
        Ok(key.map(|key| self.storage.public_url(&key)))
    }

    pub(super) async fn stored_file(&self, id: i32, user_id: &str) -> Result<StoredFile> {
        select_stored!(
            r#"id = ? AND user_id = ? AND upload_status != 'deleted' AND purpose IN ('drive', 'memo')"#,
            id,
            user_id
        )
        .fetch_optional(&self.database)
        .await?
        .ok_or(AppError::DriveAssetNotFound)
    }

    /// Opens a file to everybody, at an address that does not say whose it is. Returns `false` when it has changed and needs another
    /// look.
    async fn publish(&self, file: &StoredFile, deadline: Instant) -> Result<bool> {
        // Forms send this along with other changes, which must not fail because an older public file cannot be copied.
        if file.is_public {
            return Ok(true);
        }
        let tiers = Tiers::parse(&file.storage_tiers);
        if tiers.google_drive && !tiers.object_storage {
            if file.size_bytes > MAX_OBJECT_BYTES {
                return Err(AppError::DriveFileTooLarge);
            }
            if !self.promote(file, PUBLISHED, deadline).await? {
                return Err(AppError::DriveAllTiersFailed);
            }
            return Ok(false);
        }
        // Uploads that are still running arrive at the key they were given.
        let s3_key = if tiers.object_storage {
            new_public_key(&file.name)
        } else {
            file.s3_key.clone()
        };
        let is_copied = tiers.object_storage && self.storage.copy_named(&file.s3_key, &s3_key, &file.mime_type, &file.name).await?;
        if tiers.object_storage && !is_copied {
            tracing::warn!(id = file.id, "a file was missing in object storage");
            if !tiers.google_drive || file.google_drive_id.is_none() {
                return Err(AppError::DriveAllTiersFailed);
            }
            // The next look copies it from there.
            sqlx::query!(
                "UPDATE cloud_assets SET storage_tiers = ? WHERE id = ? AND s3_key = ? AND storage_tiers = ?",
                GOOGLE_DRIVE,
                file.id,
                file.s3_key,
                file.storage_tiers
            )
            .execute(&self.database)
            .await?;
            return Ok(false);
        }
        let published = sqlx::query!(
            "UPDATE cloud_assets SET s3_key = ?, is_public = TRUE, updated_at = ? WHERE id = ? AND s3_key = ? AND storage_tiers = ?",
            s3_key,
            Timestamp::now(),
            file.id,
            file.s3_key,
            file.storage_tiers
        )
        .execute(&self.database)
        .await?;
        let is_published = published.rows_affected() > 0;
        if is_copied {
            // One of the two is left without a record.
            self.storage.delete_quietly(if is_published { &file.s3_key } else { &s3_key }).await;
        }
        Ok(is_published)
    }

    /// Closes a file and moves it away from its public address. Returns `false` when it has changed and needs another look.
    async fn hide(&self, file: &StoredFile) -> Result<bool> {
        if !file.is_public {
            return Ok(true);
        }
        let tiers = Tiers::parse(&file.storage_tiers);
        // Uploads that are still running arrive at the key they were given, and nobody has seen the address of that.
        let s3_key = if tiers == Tiers::default() {
            file.s3_key.clone()
        } else {
            file.new_key()
        };
        let mut storage_tiers = file.storage_tiers.as_str();
        if tiers.object_storage && !self.storage.copy(&file.s3_key, &s3_key, &file.mime_type).await? {
            tracing::warn!(id = file.id, "a public file was missing in object storage");
            // Then whoever publishes the file again gets it copied from there.
            if tiers.google_drive && file.google_drive_id.is_some() {
                storage_tiers = GOOGLE_DRIVE;
            }
        }
        let hidden = sqlx::query!(
            "
            UPDATE cloud_assets
            SET s3_key = ?, storage_tiers = ?, is_public = FALSE, updated_at = ?
            WHERE id = ? AND s3_key = ? AND storage_tiers = ?
            ",
            s3_key,
            storage_tiers,
            Timestamp::now(),
            file.id,
            file.s3_key,
            file.storage_tiers
        )
        .execute(&self.database)
        .await?;
        if hidden.rows_affected() == 0 {
            if tiers.object_storage {
                self.storage.delete_quietly(&s3_key).await;
            }
            return Ok(false);
        }
        if tiers.object_storage {
            match self.empty_key(&file.s3_key).await {
                Ok(true) => {}
                Ok(false) => {
                    self.stay_public(file, &s3_key).await?;
                    self.storage.delete_quietly(&s3_key).await;
                    return Err(still_open());
                }
                Err(error) => {
                    // Only one of the two keys may still have the file, so none of them can be deleted.
                    tracing::error!(%error, id = file.id, public_key = file.s3_key, copy = s3_key, "a file may be left at two keys");
                    self.stay_public(file, &s3_key).await?;
                    return Err(still_open());
                }
            }
        }
        Ok(true)
    }

    /// Takes back that a file was hidden, because it can still be opened. Then the client can try again.
    async fn stay_public(&self, file: &StoredFile, s3_key: &str) -> Result<()> {
        let restored = sqlx::query!(
            "UPDATE cloud_assets SET s3_key = ?, storage_tiers = ?, is_public = TRUE, updated_at = ? WHERE id = ? AND s3_key = ?",
            file.s3_key,
            file.storage_tiers,
            file.updated_at,
            file.id,
            s3_key
        )
        .execute(&self.database)
        .await?;
        if restored.rows_affected() == 0 {
            tracing::error!(
                id = file.id,
                s3_key = file.s3_key,
                "a public file without a record can still be opened"
            );
        }
        Ok(())
    }
}

fn still_open() -> AppError {
    AppError::InternalError("a public file could not be deleted from its address".into())
}
