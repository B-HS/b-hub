use std::collections::BTreeSet;

use chrono::TimeDelta;
use serde::Serialize;
use sqlx::{AssertSqlSafe, MySql, MySqlPool, QueryBuilder, query_scalar};

use super::{Result, Trip, picture::PictureStorage, record::push_list};
use crate::time::Timestamp;

/// How long a new picture may wait until something shows it.
const GRACE: TimeDelta = TimeDelta::hours(24);
const DELETED_AT_ONCE: u32 = 100;

/// Holds for an `upload` that nothing shows. Every column with addresses of pictures has to be here, or pictures that are in use are
/// deleted.
///
/// Addresses are found by the name of the file, because the editor also stores those that Next.js wrote with the original address inside.
/// Posts that were hidden count, because they can come back.
const IS_UNUSED: &str = "
    NOT EXISTS (
        SELECT 1 FROM trip_booking_attachment AS attachment
        WHERE attachment.upload_id = upload.id
           OR attachment.url LIKE CONCAT('%', SUBSTRING_INDEX(upload.`key`, '/', -1), '%')
    )
    AND NOT EXISTS (
        SELECT 1 FROM trip_profile AS profile
        WHERE profile.banner_upload_id = upload.id
           OR profile.banner_url LIKE CONCAT('%', SUBSTRING_INDEX(upload.`key`, '/', -1), '%')
           OR profile.image LIKE CONCAT('%', SUBSTRING_INDEX(upload.`key`, '/', -1), '%')
    )
    AND NOT EXISTS (
        SELECT 1 FROM trip_post AS post
        WHERE JSON_SEARCH(post.body, 'one', CONCAT('%', SUBSTRING_INDEX(upload.`key`, '/', -1), '%')) IS NOT NULL
    )";

/// Which pictures a purge has found and deleted.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Purged {
    /// Whether nothing was deleted, because this only looked for what would be.
    is_preview: bool,
    scanned: usize,
    /// The keys of those that were deleted, or that would be if this was only a preview.
    deleted: Vec<String>,
}

impl Trip {
    /// Deletes pictures of a trip or a profile that does not show them anymore, unless something else does. Nobody waits for that, and what
    /// fails is left to the scheduled purge.
    pub fn release(&self, keys: Vec<String>) {
        if keys.is_empty() || self.pictures.is_none() {
            return;
        }
        if !self.deletes_pictures {
            tracing::info!(?keys, "pictures that a trip or a profile stopped showing were kept");
            return;
        }
        let trip = self.clone();
        self.services.background.spawn("trip upload purge", async move {
            for key in BTreeSet::from_iter(keys) {
                trip.purge_logged(&key).await;
            }
        });
    }

    /// Deletes old pictures that nothing shows, a limited number at a time. This is for the scheduler. It is only a preview when the settings
    /// do not allow to delete anything.
    #[allow(dead_code, reason = "the scheduled jobs are not part of this branch yet")]
    pub async fn purge_pictures(&self) -> Result<Purged> {
        if !self.deletes_pictures {
            return self.preview_picture_purge().await;
        }
        let mut purged = Purged {
            is_preview: false,
            scanned: 0,
            deleted: Vec::new(),
        };
        if self.pictures.is_none() {
            return Ok(purged);
        }
        for key in find_unused(&self.jobs, Some(DELETED_AT_ONCE)).await? {
            purged.scanned += 1;
            if self.purge_logged(&key).await {
                purged.deleted.push(key);
            }
        }
        Ok(purged)
    }

    /// Lists all pictures that [`Self::purge_pictures`] would delete if it ran again and again. This needs no storage and changes nothing.
    #[allow(dead_code, reason = "the scheduled jobs are not part of this branch yet")]
    pub async fn preview_picture_purge(&self) -> Result<Purged> {
        let deleted = find_unused(&self.jobs, None).await?;
        Ok(Purged {
            is_preview: true,
            scanned: deleted.len(),
            deleted,
        })
    }

    async fn purge_logged(&self, key: &str) -> bool {
        let Some(storage) = &self.pictures else {
            return false;
        };
        let _deleting = self.deleting.lock().await;
        purge(&self.jobs, storage, key).await.unwrap_or_else(|error| {
            tracing::warn!(error, key, "a picture that nothing shows could not be deleted");
            false
        })
    }
}

/// The keys of old pictures that nothing shows, from the oldest.
async fn find_unused(database: &MySqlPool, limit: Option<u32>) -> sqlx::Result<Vec<String>> {
    let sql = format!(
        "SELECT upload.`key` FROM trip_upload AS upload WHERE upload.created_at < ? AND {IS_UNUSED} ORDER BY upload.created_at, upload.id LIMIT ?"
    );
    sqlx::query_scalar(AssertSqlSafe(sql))
        .bind(Timestamp::now() - GRACE)
        .bind(limit.unwrap_or(u32::MAX))
        .fetch_all(database)
        .await
}

/// Deletes a picture unless something shows it, and returns whether it did. The record stays locked until the file is gone, so that nobody
/// attaches the picture meanwhile. If the file cannot be deleted, the record stays as well.
async fn purge(database: &MySqlPool, storage: &PictureStorage, key: &str) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
    // Searching for the key while locking would lock all other records as well.
    let ids = query_scalar!("SELECT id FROM trip_upload WHERE `key` = ?", key);
    let ids = ids.fetch_all(database).await?;
    if ids.is_empty() {
        return Ok(false);
    }
    let mut transaction = database.begin().await?;
    let mut locking: QueryBuilder<MySql> = QueryBuilder::new("SELECT id FROM trip_upload WHERE id IN ");
    push_list(&mut locking, &ids);
    locking.push(" ORDER BY id FOR UPDATE");
    let locked: Vec<String> = locking.build_query_scalar().fetch_all(&mut *transaction).await?;
    let mut checking: QueryBuilder<MySql> = QueryBuilder::new("SELECT COUNT(*) FROM trip_upload AS upload WHERE upload.id IN ");
    push_list(&mut checking, &ids);
    checking.push(" AND ").push(IS_UNUSED);
    let unused: i64 = checking.build_query_scalar().fetch_one(&mut *transaction).await?;
    if locked.is_empty() || usize::try_from(unused)? < locked.len() {
        return Ok(false);
    }
    storage.delete(key).await?;
    let mut deleting: QueryBuilder<MySql> = QueryBuilder::new("DELETE FROM trip_upload WHERE id IN ");
    push_list(&mut deleting, &ids);
    deleting.build().execute(&mut *transaction).await?;
    transaction.commit().await?;
    Ok(true)
}
