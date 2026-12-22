use std::time::Duration;

use chrono::TimeDelta;
use futures_util::{StreamExt, stream};
use sqlx::QueryBuilder;

use super::{Drive, tiers::Tiers};
use crate::{
    error::{AppError, Result},
    time::Timestamp,
};

const UNUSED_AFTER: TimeDelta = TimeDelta::days(30);
const POPULAR_ACCESSES: i32 = 5;
const MAX_PROMOTED_BYTES: i64 = 100 * 1024 * 1024;
const EVICTION_BATCH: u32 = 500;
const PROMOTION_BATCH: u32 = 50;
const CONCURRENT_DELETIONS: usize = 8;
/// Large files take a while to copy, but a stalled copy must not block the others.
const COPY_TIMEOUT: Duration = Duration::from_mins(5);

impl Drive {
    /// Frees object storage from files that nobody opened lately and that are on Google Drive as well.
    pub async fn evict_unused(&self) -> Result<usize> {
        let unused_since = Timestamp::now() - UNUSED_AFTER;
        let rows = sqlx::query!(
            "
            SELECT id, s3_key, storage_tiers
            FROM cloud_assets
            WHERE storage_tiers LIKE '%L1%' AND gdrive_file_id IS NOT NULL AND COALESCE(last_viewed_at, created_at) < ?
            LIMIT ?
            ",
            unused_since,
            EVICTION_BATCH
        )
        .fetch_all(&self.database)
        .await?;
        let evicted: Vec<i32> = stream::iter(rows)
            .filter(|row| std::future::ready(Tiers::parse(&row.storage_tiers).google_drive))
            .map(async |row| match self.storage.delete(&row.s3_key).await {
                Ok(()) => Some(row.id),
                Err(error) => {
                    tracing::warn!(%error, id = row.id, "a file could not be evicted");
                    None
                }
            })
            .buffer_unordered(CONCURRENT_DELETIONS)
            .filter_map(std::future::ready)
            .collect()
            .await;
        if evicted.is_empty() {
            return Ok(0);
        }

        let mut transaction = self.database.begin().await?;
        let mut query = QueryBuilder::new("UPDATE cloud_assets SET storage_tiers = 'L3', updated_at = ");
        query.push_bind(Timestamp::now()).push(" WHERE id IN (");
        let mut ids = query.separated(", ");
        for id in &evicted {
            ids.push_bind(id);
        }
        query.push(")").build().execute(&mut *transaction).await?;

        let mut query = QueryBuilder::new("INSERT INTO storage_lifecycle_logs (asset_id, action, from_tier, to_tier, reason) ");
        query.push_values(&evicted, |mut row, id| {
            row.push_bind(id)
                .push("'evict_l1', 'L1', 'L3'")
                .push_bind(format!("{}일 미접근", UNUSED_AFTER.num_days()));
        });
        query.build().execute(&mut *transaction).await?;
        transaction.commit().await?;
        Ok(evicted.len())
    }

    /// Copies files that are opened often from Google Drive to the faster object storage.
    pub async fn promote_popular(&self) -> Result<usize> {
        let viewed_since = Timestamp::now() - UNUSED_AFTER;
        let rows = sqlx::query!(
            r#"
            SELECT id, s3_key, gdrive_file_id AS "google_drive_id!", storage_tiers, mime_type
            FROM cloud_assets
            WHERE storage_tiers NOT LIKE '%L1%' AND gdrive_file_id IS NOT NULL AND access_count >= ? AND size_bytes <= ?
              AND last_viewed_at >= ?
            LIMIT ?
            "#,
            POPULAR_ACCESSES,
            MAX_PROMOTED_BYTES,
            viewed_since,
            PROMOTION_BATCH
        )
        .fetch_all(&self.database)
        .await?;

        let mut promoted = 0;
        for row in rows {
            let copy = tokio::time::timeout(
                COPY_TIMEOUT,
                self.copy_to_storage(&row.google_drive_id, &row.s3_key, &row.mime_type),
            );
            match copy.await {
                Ok(Ok(true)) => {}
                Ok(Ok(false)) => return Ok(promoted),
                Ok(Err(error)) => {
                    tracing::warn!(%error, id = row.id, "a file could not be promoted");
                    continue;
                }
                Err(_) => {
                    tracing::warn!(id = row.id, "copying a file took too long");
                    continue;
                }
            }
            let tiers = if Tiers::parse(&row.storage_tiers).google_drive {
                "L1,L3"
            } else {
                "L1"
            };
            sqlx::query!(
                "UPDATE cloud_assets SET storage_tiers = ?, updated_at = ? WHERE id = ?",
                tiers,
                Timestamp::now(),
                row.id
            )
            .execute(&self.database)
            .await?;
            sqlx::query!(
                "INSERT INTO storage_lifecycle_logs (asset_id, action, from_tier, to_tier, reason) VALUES (?, 'promote_l1', ?, ?, ?)",
                row.id,
                row.storage_tiers,
                tiers,
                format!("accessCount >= {POPULAR_ACCESSES}")
            )
            .execute(&self.database)
            .await?;
            promoted += 1;
        }
        Ok(promoted)
    }

    /// Returns whether a drive to copy from is connected.
    async fn copy_to_storage(&self, google_drive_id: &str, s3_key: &str, mime_type: &str) -> Result<bool> {
        let Some(file) = self.google_drive.open(google_drive_id).await? else {
            return Ok(false);
        };
        let content = file.bytes().await.map_err(|error| AppError::InternalError(error.into()))?;
        self.storage.upload(s3_key, content, mime_type).await?;
        Ok(true)
    }
}
