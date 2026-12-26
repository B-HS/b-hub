use std::time::Duration;

use chrono::TimeDelta;
use futures_util::{StreamExt, TryStreamExt, stream};
use serde::Serialize;
use sqlx::QueryBuilder;
use tokio::time::Instant;

use super::{
    Drive,
    folder::CONCURRENT_FILES,
    push_list,
    status::ABANDONED,
    tiers::{MAX_OBJECT_BYTES, StoredFile, Tiers},
};
use crate::{
    error::{AppError, Result},
    time::Timestamp,
};

const UNUSED_AFTER: TimeDelta = TimeDelta::days(30);
const POPULAR_ACCESSES: i32 = 5;
const EVICTION_BATCH: u32 = 500;
const PROMOTION_BATCH: u32 = 50;
const CLEANING_BATCH: u32 = 500;
/// For counting what a job would come to in the end.
const EVERYTHING: u32 = u32::MAX;
/// Large files take a while to copy, but a stalled copy must not block the others.
const COPY_TIMEOUT: Duration = Duration::from_mins(5);

/// What became of the files that nobody opened lately.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Eviction {
    pub evicted: usize,
    /// Files that stay, because Google Drive does not have them although their records say so.
    pub missing_on_google_drive: usize,
}

impl Drive {
    /// Frees object storage from files that nobody opened lately and that are on Google Drive as well. Public files stay, because
    /// their addresses lead there. Google Drive is asked for each of them, since this deletes the only other copy.
    pub async fn evict_unused(&self) -> Result<Eviction> {
        self.require_google_drive().await?;
        let unused_since = Timestamp::now() - UNUSED_AFTER;
        let mut eviction = Eviction::default();
        // Files that have to stay must not keep the job from reaching the others.
        let mut after = Some(0);
        while let Some(id) = after.filter(|_| eviction.evicted < EVICTION_BATCH as usize) {
            let files = self.unused_files(unused_since, id, EVICTION_BATCH).await?;
            after = files.last().filter(|_| files.len() == EVICTION_BATCH as usize).map(|file| file.id);
            let (found, missing) = self.split_by_copy(files).await;
            eviction.missing_on_google_drive += missing;
            eviction.evicted += self.evict_all(found, unused_since).await;
        }
        if eviction.missing_on_google_drive > 0 {
            tracing::error!(
                files = eviction.missing_on_google_drive,
                "Google Drive lacks files that it should have"
            );
        }
        Ok(eviction)
    }

    async fn require_google_drive(&self) -> Result<()> {
        if self.google_drive.is_readable().await? {
            Ok(())
        } else {
            Err(AppError::ServiceNotConfigured)
        }
    }

    /// Leaves only the files that Google Drive has, and counts those that it lacks. Nothing is known about a file when Google does not
    /// answer, so it is left out as well.
    async fn split_by_copy(&self, files: Vec<StoredFile>) -> (Vec<StoredFile>, usize) {
        let checked: Vec<_> = stream::iter(files)
            .map(async |file| {
                let has_copy = self.has_copy(&file).await;
                (file, has_copy)
            })
            .buffered(CONCURRENT_FILES)
            .collect()
            .await;
        let missing = checked.iter().filter(|(_, has_copy)| matches!(has_copy, Ok(false))).count();
        let found = checked.into_iter().filter(|(_, has_copy)| matches!(has_copy, Ok(true)));
        (found.map(|(file, _)| file).collect(), missing)
    }

    async fn has_copy(&self, file: &StoredFile) -> Result<bool> {
        let Some(id) = &file.google_drive_id else {
            return Ok(false);
        };
        let has_copy = self.google_drive.has(id, file.size_bytes).await;
        if let Ok(false) = has_copy {
            tracing::warn!(id = file.id, "Google Drive does not have a file with the size in its record");
        }
        has_copy
    }

    async fn evict_all(&self, files: Vec<StoredFile>, unused_since: Timestamp) -> usize {
        let evictions = stream::iter(files)
            .map(async |file| {
                let (drive, id) = (self.clone(), file.id);
                // A file must not stay half evicted when the job is broken off.
                let eviction = self
                    .background
                    .complete("eviction of a file", async move { drive.evict(&file, unused_since).await })
                    .await;
                eviction.unwrap_or_else(|error| {
                    tracing::warn!(%error, id, "a file could not be evicted");
                    false
                })
            })
            .buffer_unordered(CONCURRENT_FILES)
            .filter(|is_evicted| std::future::ready(*is_evicted));
        evictions.count().await
    }

    /// Tells what evicting would come to in the end. Fails when Google does not answer for a file, because the numbers would be wrong.
    pub async fn count_unused(&self) -> Result<Eviction> {
        self.require_google_drive().await?;
        let files = self.unused_files(Timestamp::now() - UNUSED_AFTER, 0, EVERYTHING).await?;
        let copies: Vec<_> = stream::iter(files)
            .map(async |file| self.has_copy(&file).await)
            .buffer_unordered(CONCURRENT_FILES)
            .try_collect()
            .await?;
        let evicted = copies.iter().filter(|has_copy| **has_copy).count();
        Ok(Eviction {
            evicted,
            missing_on_google_drive: copies.len() - evicted,
        })
    }

    /// Finds files with a higher number than `after`.
    async fn unused_files(&self, unused_since: Timestamp, after: i32, limit: u32) -> sqlx::Result<Vec<StoredFile>> {
        sqlx::query_as!(
            StoredFile,
            r#"
            SELECT id, user_id, s3_key, mime_type, size_bytes, is_public AS "is_public: bool", storage_tiers,
                   gdrive_file_id AS google_drive_id, upload_token, updated_at
            FROM cloud_assets
            WHERE storage_tiers LIKE '%L1%' AND storage_tiers LIKE '%L3%' AND gdrive_file_id IS NOT NULL AND COALESCE(last_viewed_at, created_at) < ?
              AND is_public = FALSE AND id > ?
            ORDER BY id
            LIMIT ?
            "#,
            unused_since,
            after,
            limit
        )
        .fetch_all(&self.database)
        .await
    }

    /// Leaves a file to Google Drive alone. Returns `false` when it has changed, was opened meanwhile or could not be deleted.
    async fn evict(&self, file: &StoredFile, unused_since: Timestamp) -> Result<bool> {
        // Whoever publishes the file from now on copies it from Google Drive. The new key keeps that copy from being deleted here.
        let s3_key = file.new_key();
        let released = sqlx::query!(
            "
            UPDATE cloud_assets
            SET s3_key = ?, storage_tiers = 'L3'
            WHERE id = ? AND s3_key = ? AND storage_tiers = ? AND is_public = FALSE AND COALESCE(last_viewed_at, created_at) < ?
            ",
            s3_key,
            file.id,
            file.s3_key,
            file.storage_tiers,
            unused_since
        )
        .execute(&self.database)
        .await?;
        if released.rows_affected() == 0 {
            return Ok(false);
        }
        match self.empty_key(&file.s3_key).await {
            Ok(true) => {}
            Ok(false) => {
                let restored = sqlx::query!(
                    "UPDATE cloud_assets SET s3_key = ?, storage_tiers = ? WHERE id = ? AND s3_key = ? AND storage_tiers = 'L3'",
                    file.s3_key,
                    file.storage_tiers,
                    file.id,
                    s3_key
                )
                .execute(&self.database)
                .await?;
                if restored.rows_affected() == 0 {
                    tracing::error!(id = file.id, s3_key = file.s3_key, "an object without a record is left");
                }
                return Ok(false);
            }
            // A record of a file that is gone would do more harm than a private file without a record.
            Err(error) => tracing::error!(%error, id = file.id, s3_key = file.s3_key, "an object without a record may be left"),
        }
        let reason = format!("{}일 미접근", UNUSED_AFTER.num_days());
        self.record_move(file.id, "evict_l1", "L1", "L3", &reason).await?;
        Ok(true)
    }

    async fn record_move(&self, id: i32, action: &str, from: &str, to: &str, reason: &str) -> sqlx::Result<()> {
        sqlx::query!(
            "INSERT INTO storage_lifecycle_logs (asset_id, action, from_tier, to_tier, reason) VALUES (?, ?, ?, ?, ?)",
            id,
            action,
            from,
            to,
            reason
        )
        .execute(&self.database)
        .await
        .map(drop)
    }

    /// Copies files that are opened often from Google Drive to the faster object storage.
    pub async fn promote_popular(&self) -> Result<usize> {
        let files = self.popular_files(PROMOTION_BATCH).await?;
        let reason = format!("accessCount >= {POPULAR_ACCESSES}");
        let mut promoted = 0;
        for file in files {
            match self.promote(&file, &reason, Instant::now() + COPY_TIMEOUT).await {
                Ok(true) => promoted += 1,
                Ok(false) => break,
                Err(error) => tracing::warn!(%error, id = file.id, "a file could not be promoted"),
            }
        }
        Ok(promoted)
    }

    pub async fn count_popular(&self) -> Result<usize> {
        Ok(self.popular_files(EVERYTHING).await?.len())
    }

    async fn popular_files(&self, limit: u32) -> sqlx::Result<Vec<StoredFile>> {
        let viewed_since = Timestamp::now() - UNUSED_AFTER;
        sqlx::query_as!(
            StoredFile,
            r#"
            SELECT id, user_id, s3_key, mime_type, size_bytes, is_public AS "is_public: bool", storage_tiers,
                   gdrive_file_id AS google_drive_id, upload_token, updated_at
            FROM cloud_assets
            WHERE storage_tiers NOT LIKE '%L1%' AND gdrive_file_id IS NOT NULL AND access_count >= ? AND size_bytes <= ?
              AND last_viewed_at >= ? AND upload_status = 'ready'
            LIMIT ?
            "#,
            POPULAR_ACCESSES,
            MAX_OBJECT_BYTES,
            viewed_since,
            limit
        )
        .fetch_all(&self.database)
        .await
    }

    /// Copies a file from Google Drive to object storage. Returns `false` when there is no drive to copy from.
    pub(super) async fn promote(&self, file: &StoredFile, reason: &str, deadline: Instant) -> Result<bool> {
        let Some(google_drive_id) = &file.google_drive_id else {
            return Ok(false);
        };
        let copy = async {
            let Some(content) = self.google_drive.open(google_drive_id).await? else {
                return Ok(false);
            };
            self.storage.upload_response(&file.s3_key, content, &file.mime_type).await?;
            Ok::<_, AppError>(true)
        };
        let Ok(is_copied) = tokio::time::timeout_at(deadline, copy).await else {
            tracing::warn!(id = file.id, "copying a file took too long");
            return Err(AppError::DriveL3DownloadFailed);
        };
        if !is_copied? {
            return Ok(false);
        }

        let tiers = if Tiers::parse(&file.storage_tiers).google_drive {
            "L1,L3"
        } else {
            "L1"
        };
        let updated = sqlx::query!(
            "UPDATE cloud_assets SET storage_tiers = ? WHERE id = ? AND s3_key = ?",
            tiers,
            file.id,
            file.s3_key
        )
        .execute(&self.database)
        .await?;
        if updated.rows_affected() == 0 {
            self.storage.delete_quietly(&file.s3_key).await;
            return Ok(true);
        }
        self.record_move(file.id, "promote_l1", &file.storage_tiers, tiers, reason).await?;
        Ok(true)
    }

    pub async fn count_abandoned_uploads(&self) -> Result<usize> {
        let mut query = QueryBuilder::new("SELECT COUNT(*) FROM cloud_assets WHERE ");
        let count: i64 = query.push(ABANDONED).build_query_scalar().fetch_one(&self.database).await?;
        Ok(usize::try_from(count).unwrap_or_default())
    }

    /// Deletes what is left of uploads that broke off.
    pub async fn clean_uploads(&self) -> Result<usize> {
        // From here on, nothing that is about to be deleted can finish any more.
        let mut query = QueryBuilder::new("UPDATE cloud_assets SET upload_token = NULL WHERE upload_token IS NOT NULL AND ");
        query.push(ABANDONED).build().execute(&self.database).await?;

        let mut query = QueryBuilder::new("SELECT id, s3_key, gdrive_file_id FROM cloud_assets WHERE upload_token IS NULL AND ");
        query.push(ABANDONED).push(" ORDER BY id LIMIT ").push_bind(CLEANING_BATCH);
        let rows: Vec<(i32, String, Option<String>)> = query.build_query_as().fetch_all(&self.database).await?;
        let cleaned: Vec<i32> = stream::iter(rows)
            .map(async |(id, s3_key, google_drive_id)| {
                let deleted = self.delete_stored(&s3_key, google_drive_id.as_deref()).await;
                deleted.is_ok().then_some(id)
            })
            .buffer_unordered(CONCURRENT_FILES)
            .filter_map(std::future::ready)
            .collect()
            .await;
        if cleaned.is_empty() {
            return Ok(0);
        }
        let mut query = QueryBuilder::new("DELETE FROM cloud_assets WHERE id IN ");
        push_list(&mut query, &cleaned);
        query.build().execute(&self.database).await?;
        Ok(cleaned.len())
    }
}
