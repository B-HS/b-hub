//! Deletes what nobody can bring back anymore. No job does that: it happens along with what a user does anyway.

use std::collections::HashSet;

use chrono::TimeDelta;
use serde::Serialize;
use sqlx::{MySqlConnection, types::Json};
use uuid::Uuid;

use super::{Memo, space::Space};
use crate::{
    error::{AppError, Result, retry_locked},
    time::Timestamp,
};

/// How long something can be taken back: files that are in no text anymore, and requests that are sent again.
const KEPT: TimeDelta = TimeDelta::days(30);
const HISTORY_KEPT: TimeDelta = TimeDelta::days(180);
/// How much is deleted at a time. The next time goes on with it.
const FILES_AT_ONCE: u32 = 50;
const ROWS_AT_ONCE: u32 = 1000;

/// How much was deleted by a user.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Purged {
    page_count: u64,
}

impl Memo {
    /// Deletes something for good that a user has put into the trash, or everything.
    pub async fn delete_from_trash(&self, user_id: &str, page_id: Option<Uuid>) -> Result<Purged> {
        let space = self.space(user_id).await?;
        let roots = match page_id {
            Some(id) => {
                let page = self.found(user_id, &id.to_string()).await?;
                if page.trash_root_id.as_ref() != Some(&page.id) {
                    return Err(AppError::MemoNotInTrash);
                }
                vec![page.id]
            }
            None => {
                // Rows that went there with their source have the name of that, and there may be sources without any.
                sqlx::query_scalar!(
                    r#"SELECT DISTINCT trash_root_id AS "id!" FROM memo_page WHERE space_id = ? AND trash_root_id IS NOT NULL
                       UNION SELECT source.id FROM memo_source AS source JOIN memo_page AS page ON page.id = source.database_id
                             WHERE page.space_id = ? AND source.trashed_at IS NOT NULL"#,
                    space.id,
                    space.id
                )
                .fetch_all(&self.database)
                .await?
            }
        };
        let mut page_count = 0;
        let mut files = HashSet::new();
        for root_id in roots {
            let (count, used) = retry_locked(|| self.try_delete_root(user_id, &root_id)).await?;
            page_count += count;
            files.extend(used);
        }
        // The user wants the space back now, and not when somebody could not undo it anymore.
        self.delete_lost_files(&space, files);
        Ok(Purged { page_count })
    }

    /// Deletes everything that went into the trash together. Returns how many pages that were, and the files that they had.
    async fn try_delete_root(&self, user_id: &str, root_id: &str) -> sqlx::Result<(u64, Vec<String>)> {
        let mut transaction = self.database.begin().await?;
        let mut space = Space::lock(&mut transaction, user_id).await?;
        // Rows of sources that were deleted before their database go with it as well.
        sqlx::query!(
            "UPDATE memo_page JOIN memo_source AS source ON source.id = memo_page.trash_root_id
             JOIN memo_page AS page ON page.id = source.database_id AND page.trash_root_id = ?
             SET memo_page.trash_root_id = ?",
            root_id,
            root_id
        )
        .execute(&mut *transaction)
        .await?;
        let files = sqlx::query_scalar!(
            r#"SELECT used.file_id AS "id!" FROM memo_file_page AS used JOIN memo_page AS page ON page.id = used.page_id WHERE page.trash_root_id = ?
               UNION SELECT value.file_id FROM memo_value AS value JOIN memo_page AS page ON page.id = value.page_id
                     WHERE page.trash_root_id = ? AND value.file_id IS NOT NULL
               UNION SELECT cover->>'$.fileId' FROM memo_page WHERE trash_root_id = ? AND cover->>'$.fileId' IS NOT NULL"#,
            root_id,
            root_id,
            root_id
        )
        .fetch_all(&mut *transaction)
        .await?;
        // The user may have taken it out of the trash meanwhile.
        sqlx::query!(
            "UPDATE memo_change JOIN (
                 SELECT id, ROW_NUMBER() OVER (ORDER BY id) AS place FROM memo_page WHERE trash_root_id = ?
             ) AS gone ON gone.id = memo_change.entity_id
             SET seq = ? + gone.place, is_deleted = TRUE, page_id = NULL, changed_at = ?
             WHERE memo_change.space_id = ? AND memo_change.entity = 'page'",
            root_id,
            space.seq,
            Timestamp::now(),
            space.id
        )
        .execute(&mut *transaction)
        .await?;
        let deleted = sqlx::query!("DELETE FROM memo_page WHERE trash_root_id = ?", root_id)
            .execute(&mut *transaction)
            .await?
            .rows_affected();
        space.seq += deleted;
        let source = sqlx::query!(
            "DELETE source FROM memo_source AS source JOIN memo_page AS page ON page.id = source.database_id
             WHERE source.id = ? AND page.space_id = ? AND source.trashed_at IS NOT NULL",
            root_id,
            space.id
        );
        if source.execute(&mut *transaction).await?.rows_affected() > 0 {
            space.record_deleted_source(&mut transaction, root_id).await?;
        }
        detach_files(&mut transaction, &space.id).await?;
        space.save(&mut transaction).await?;
        transaction.commit().await?;
        self.live.changed(&space.user_id, space.seq);
        Ok((deleted, files))
    }

    /// Deletes files of a user that nothing needs anymore, while nobody waits for it: those that were in no text for a while, and some that
    /// have just lost their page.
    pub(super) fn delete_lost_files(&self, space: &Space, just_lost: HashSet<String>) {
        let (memo, space) = (self.clone(), space.clone());
        self.background.spawn("memo-files", async move {
            if let Err(error) = memo.try_delete_lost_files(&space, just_lost).await {
                tracing::error!(%error, space_id = space.id, "files that no memo needs are left");
            }
        });
    }

    async fn try_delete_lost_files(&self, space: &Space, just_lost: HashSet<String>) -> Result<()> {
        let limit = FILES_AT_ONCE.max(u32::try_from(just_lost.len()).unwrap_or(u32::MAX));
        let lost = sqlx::query_scalar!(
            "SELECT file.id FROM memo_file AS file
             WHERE file.space_id = ? AND (file.detached_at < ? OR file.id IN (
                       SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS just_lost
                   ))
                   AND NOT EXISTS (SELECT 1 FROM memo_file_page WHERE memo_file_page.file_id = file.id)
                   AND NOT EXISTS (SELECT 1 FROM memo_value WHERE memo_value.file_id = file.id)
                   AND NOT EXISTS (
                       SELECT 1 FROM memo_page AS page LEFT JOIN memo_version AS version ON version.page_id = page.id
                       WHERE page.space_id = file.space_id AND (page.cover->>'$.fileId' = file.id OR JSON_CONTAINS(version.file_ids, JSON_QUOTE(file.id)))
                   )
             LIMIT ?",
            space.id,
            Timestamp::now() - KEPT,
            Json(just_lost),
            limit
        );
        for id in lost.fetch_all(&self.database).await? {
            let asset_id = retry_locked(|| self.forget_file(&space.id, &id)).await?;
            if let Some(asset_id) = asset_id.flatten() {
                self.delete_content(&space.user_id, asset_id).await?;
            }
        }
        Ok(())
    }

    /// Deletes versions of a page that have become too many, and records that are too old. This goes along with every new version, so
    /// nothing piles up where somebody writes.
    pub(super) async fn delete_old_history(&self, page_id: &str) -> sqlx::Result<()> {
        // Those with a name always stay. Of the others, one is left for each hour after a day, and one for each day after 30.
        sqlx::query!(
            "DELETE FROM memo_version WHERE id IN (SELECT id FROM (
                 SELECT id, created_at, ROW_NUMBER() OVER (
                     PARTITION BY IF(created_at < NOW(3) - INTERVAL 30 DAY, DATE(created_at), DATE_FORMAT(created_at, '%Y-%m-%d %H'))
                     ORDER BY created_at DESC, id DESC
                 ) AS place
                 FROM memo_version WHERE page_id = ? AND name IS NULL AND created_at < NOW(3) - INTERVAL 1 DAY
             ) AS version WHERE place > 1 OR created_at < NOW(3) - INTERVAL 180 DAY)",
            page_id
        )
        .execute(&self.database)
        .await?;
        let now = Timestamp::now();
        sqlx::query!(
            "DELETE FROM memo_activity WHERE ended_at < ? LIMIT ?",
            now - HISTORY_KEPT,
            ROWS_AT_ONCE
        )
        .execute(&self.database)
        .await?;
        sqlx::query!("DELETE FROM memo_mutation WHERE created_at < ? LIMIT ?", now - KEPT, ROWS_AT_ONCE)
            .execute(&self.database)
            .await?;
        sqlx::query!(
            "DELETE FROM memo_webhook_delivery WHERE created_at < ? LIMIT ?",
            now - KEPT,
            ROWS_AT_ONCE
        )
        .execute(&self.database)
        .await?;
        Ok(())
    }
}

/// Notes since when the files are in no text whose pages are gone.
async fn detach_files(connection: &mut MySqlConnection, space_id: &str) -> sqlx::Result<()> {
    sqlx::query!(
        "UPDATE memo_file SET detached_at = NOW(3)
         WHERE space_id = ? AND detached_at IS NULL AND NOT EXISTS (SELECT 1 FROM memo_file_page WHERE memo_file_page.file_id = memo_file.id)
               AND NOT EXISTS (SELECT 1 FROM memo_value WHERE memo_value.file_id = memo_file.id)",
        space_id
    )
    .execute(connection)
    .await?;
    Ok(())
}
