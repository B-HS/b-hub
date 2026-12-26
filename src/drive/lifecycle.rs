use std::time::Duration;

use chrono::TimeDelta;
use futures_util::{StreamExt, stream};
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
/// Large files take a while to copy, but a stalled copy must not block the others.
const COPY_TIMEOUT: Duration = Duration::from_mins(5);

impl Drive {
    /// Frees object storage from files that nobody opened lately and that are on Google Drive as well. Public files stay, because
    /// their addresses lead there.
    pub async fn evict_unused(&self) -> Result<usize> {
        let unused_since = Timestamp::now() - UNUSED_AFTER;
        let files = sqlx::query_as!(
            StoredFile,
            r#"
            SELECT id, user_id, s3_key, mime_type, size_bytes, is_public AS "is_public: bool", storage_tiers,
                   gdrive_file_id AS google_drive_id, upload_token, updated_at
            FROM cloud_assets
            WHERE storage_tiers LIKE '%L1%' AND gdrive_file_id IS NOT NULL AND COALESCE(last_viewed_at, created_at) < ?
              AND is_public = FALSE
            LIMIT ?
            "#,
            unused_since,
            EVICTION_BATCH
        )
        .fetch_all(&self.database)
        .await?;
        let evictions = stream::iter(files)
            .filter(|file| std::future::ready(Tiers::parse(&file.storage_tiers).google_drive))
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
        Ok(evictions.count().await)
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
        let viewed_since = Timestamp::now() - UNUSED_AFTER;
        let files = sqlx::query_as!(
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
            PROMOTION_BATCH
        )
        .fetch_all(&self.database)
        .await?;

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
