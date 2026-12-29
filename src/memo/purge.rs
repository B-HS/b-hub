//! Deletes what nobody can bring back anymore, and catches up with what was left behind.

use chrono::TimeDelta;
use serde::Serialize;
use sqlx::MySqlConnection;
use uuid::Uuid;

use super::{Memo, document::PROJECTION_VERSION, history::VERSION_INTERVAL, space::Space};
use crate::{
    error::{AppError, Result, retry_locked},
    time::Timestamp,
};

/// How long something can be taken back: pages in the trash, files that are in no text anymore, and requests that are sent again.
const KEPT: TimeDelta = TimeDelta::days(30);
/// Clients that were away for longer read everything again.
const CHANGES_KEPT: TimeDelta = TimeDelta::days(90);
const HISTORY_KEPT: TimeDelta = TimeDelta::days(180);
/// How long nobody writes before a version is made.
const QUIET: TimeDelta = TimeDelta::minutes(2);
/// How much one run does at most. The next one goes on with it.
const AT_ONCE: u32 = 200;
const ROWS_AT_ONCE: u32 = 10_000;

/// Which versions stay. Those with a name always do. Of the others, one is left for each hour after a day, and one for each day after 30.
const OLD_VERSIONS: &str = "SELECT id FROM (
    SELECT id, created_at, ROW_NUMBER() OVER (
        PARTITION BY page_id, IF(created_at < NOW(3) - INTERVAL 30 DAY, DATE(created_at), DATE_FORMAT(created_at, '%Y-%m-%d %H'))
        ORDER BY created_at DESC, id DESC
    ) AS place
    FROM memo_version WHERE name IS NULL AND created_at < NOW(3) - INTERVAL 1 DAY
) AS version WHERE place > 1 OR created_at < NOW(3) - INTERVAL 180 DAY";

/// How much was deleted by a user.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Purged {
    page_count: u64,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settled {
    /// Texts whose tables were behind.
    projected: usize,
    versions: usize,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PurgeReport {
    pages: u64,
    files: u64,
    versions: u64,
    activities: u64,
    mutations: u64,
    changes: u64,
    tags: u64,
}

struct Lost {
    id: String,
    space_id: String,
    user_id: String,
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
                sqlx::query_scalar!("SELECT id FROM memo_page WHERE space_id = ? AND trash_root_id = id", space.id)
                    .fetch_all(&self.database)
                    .await?
            }
        };
        let mut page_count = 0;
        for root_id in roots {
            page_count += self.delete_root(&root_id).await?;
        }
        Ok(Purged { page_count })
    }

    /// Deletes everything that went into the trash together.
    async fn delete_root(&self, root_id: &str) -> Result<u64> {
        Ok(retry_locked(|| self.try_delete_root(root_id)).await?)
    }

    async fn try_delete_root(&self, root_id: &str) -> sqlx::Result<u64> {
        let mut transaction = self.database.begin().await?;
        let Some(mut space) = Space::lock_of_page(&mut transaction, root_id).await? else {
            return Ok(0);
        };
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
        detach_files(&mut transaction, &space.id).await?;
        space.seq += deleted;
        space.save(&mut transaction).await?;
        transaction.commit().await?;
        self.live.changed(&space.user_id, space.seq);
        Ok(deleted)
    }

    /// Catches up with texts whose tables stayed behind when a server ended, and keeps a version of those that somebody has just written.
    pub async fn settle(&self) -> Result<Settled> {
        let mut settled = Settled::default();
        for id in self.behind(AT_ONCE).await? {
            // One that cannot be read must not keep the others waiting.
            match self.project(id).await {
                Ok(()) => settled.projected += 1,
                Err(error) => tracing::error!(%error, page_id = %id, "the tables of a memo stay behind"),
            }
        }
        for id in self.without_version(AT_ONCE).await? {
            match self.keep_version_now(id).await {
                Ok(()) => settled.versions += 1,
                Err(error) => tracing::error!(%error, page_id = %id, "a memo gets no version"),
            }
        }
        Ok(settled)
    }

    pub async fn preview_settling(&self) -> Result<Settled> {
        Ok(Settled {
            projected: self.behind(u32::MAX).await?.len(),
            versions: self.without_version(u32::MAX).await?.len(),
        })
    }

    /// Texts that nobody is about to read, but whose tables are older.
    async fn behind(&self, limit: u32) -> sqlx::Result<Vec<Uuid>> {
        let ids = sqlx::query_scalar!(
            "SELECT document.page_id FROM memo_document AS document JOIN memo_page AS page ON page.id = document.page_id
             WHERE page.updated_at < ? AND (document.projection_version < ? OR EXISTS (
                 SELECT 1 FROM memo_document_update AS content
                 WHERE content.page_id = document.page_id AND content.id > document.projected_update_id
             )) LIMIT ?",
            Timestamp::now() - QUIET,
            PROJECTION_VERSION,
            limit
        );
        Ok(to_uuids(&ids.fetch_all(&self.database).await?))
    }

    async fn without_version(&self, limit: u32) -> sqlx::Result<Vec<Uuid>> {
        let now = Timestamp::now();
        let ids = sqlx::query_scalar!(
            "SELECT document.page_id FROM memo_document AS document JOIN memo_page AS page ON page.id = document.page_id
             WHERE page.trashed_at IS NULL AND page.updated_at < ? AND NOT EXISTS (
                 SELECT 1 FROM memo_version AS version
                 WHERE version.page_id = page.id AND (version.revision = document.revision OR version.created_at > ?)
             ) LIMIT ?",
            now - QUIET,
            now - VERSION_INTERVAL,
            limit
        );
        Ok(to_uuids(&ids.fetch_all(&self.database).await?))
    }

    pub async fn purge(&self) -> Result<PurgeReport> {
        let now = Timestamp::now();
        let mut report = PurgeReport::default();
        let roots = sqlx::query_scalar!(
            "SELECT id FROM memo_page WHERE trash_root_id = id AND trashed_at < ? ORDER BY trashed_at LIMIT ?",
            now - KEPT,
            AT_ONCE
        );
        for root_id in roots.fetch_all(&self.database).await? {
            report.pages += self.delete_root(&root_id).await?;
        }
        for file in self.lost_files(AT_ONCE).await? {
            self.delete_lost_file(&file).await?;
            report.files += 1;
        }
        let versions = format!("DELETE FROM memo_version WHERE id IN (SELECT id FROM ({OLD_VERSIONS} LIMIT {ROWS_AT_ONCE}) AS old)");
        report.versions = sqlx::query(sqlx::AssertSqlSafe(versions))
            .execute(&self.database)
            .await?
            .rows_affected();
        report.activities = sqlx::query!(
            "DELETE FROM memo_activity WHERE ended_at < ? LIMIT ?",
            now - HISTORY_KEPT,
            ROWS_AT_ONCE
        )
        .execute(&self.database)
        .await?
        .rows_affected();
        report.mutations = sqlx::query!("DELETE FROM memo_mutation WHERE created_at < ? LIMIT ?", now - KEPT, ROWS_AT_ONCE)
            .execute(&self.database)
            .await?
            .rows_affected();
        report.changes = self.forget_changes(now - CHANGES_KEPT).await?;
        report.tags = sqlx::query!(
            "DELETE FROM memo_tag WHERE created_at < ? AND NOT EXISTS (SELECT 1 FROM memo_page_tag WHERE tag_id = memo_tag.id)",
            now - KEPT
        )
        .execute(&self.database)
        .await?
        .rows_affected();
        Ok(report)
    }

    pub async fn preview_purge(&self) -> Result<PurgeReport> {
        let now = Timestamp::now();
        let count = async |query: sqlx::query::QueryScalar<'_, sqlx::MySql, i64, _>| -> sqlx::Result<u64> {
            Ok(u64::try_from(query.fetch_one(&self.database).await?).unwrap_or_default())
        };
        let versions = format!("SELECT COUNT(*) FROM ({OLD_VERSIONS}) AS old");
        Ok(PurgeReport {
            pages: count(
                sqlx::query_scalar(
                    "SELECT COUNT(*) FROM memo_page AS page JOIN memo_page AS root ON root.id = page.trash_root_id WHERE root.trashed_at < ?",
                )
                .bind(now - KEPT),
            )
            .await?,
            files: self.lost_files(u32::MAX).await?.len() as u64,
            versions: count(sqlx::query_scalar(sqlx::AssertSqlSafe(versions))).await?,
            activities: count(sqlx::query_scalar("SELECT COUNT(*) FROM memo_activity WHERE ended_at < ?").bind(now - HISTORY_KEPT)).await?,
            mutations: count(sqlx::query_scalar("SELECT COUNT(*) FROM memo_mutation WHERE created_at < ?").bind(now - KEPT)).await?,
            changes: count(
                sqlx::query_scalar("SELECT COUNT(*) FROM memo_change WHERE is_deleted AND changed_at < ?").bind(now - CHANGES_KEPT),
            )
            .await?,
            tags: count(
                sqlx::query_scalar(
                    "SELECT COUNT(*) FROM memo_tag WHERE created_at < ? AND NOT EXISTS (SELECT 1 FROM memo_page_tag WHERE tag_id = memo_tag.id)",
                )
                .bind(now - KEPT),
            )
            .await?,
        })
    }

    /// Files that were in no text for a while, and that no version and no cover needs.
    async fn lost_files(&self, limit: u32) -> sqlx::Result<Vec<Lost>> {
        sqlx::query_as!(
            Lost,
            "SELECT file.id, file.space_id, space.user_id FROM memo_file AS file JOIN memo_space AS space ON space.id = file.space_id
             WHERE file.detached_at < ? AND NOT EXISTS (SELECT 1 FROM memo_file_page WHERE memo_file_page.file_id = file.id)
                   AND NOT EXISTS (
                       SELECT 1 FROM memo_page AS page LEFT JOIN memo_version AS version ON version.page_id = page.id
                       WHERE page.space_id = file.space_id AND (page.cover->>'$.fileId' = file.id OR JSON_CONTAINS(version.file_ids, JSON_QUOTE(file.id)))
                   )
             LIMIT ?",
            Timestamp::now() - KEPT,
            limit
        )
        .fetch_all(&self.database)
        .await
    }

    async fn delete_lost_file(&self, file: &Lost) -> Result<()> {
        let left = retry_locked(|| self.forget_file(&file.space_id, &file.id)).await?;
        if let Some(asset_id) = left.flatten() {
            self.delete_content(&file.user_id, asset_id).await?;
        }
        Ok(())
    }

    /// Forgets what was deleted long ago. Clients that have not heard of it begin again.
    async fn forget_changes(&self, before: Timestamp) -> sqlx::Result<u64> {
        let mut transaction = self.database.begin().await?;
        sqlx::query!(
            "UPDATE memo_space AS space JOIN (
                 SELECT space_id, MAX(seq) AS seq FROM memo_change WHERE is_deleted AND changed_at < ? GROUP BY space_id
             ) AS old ON old.space_id = space.id
             SET space.forgotten_seq = GREATEST(space.forgotten_seq, old.seq)",
            before
        )
        .execute(&mut *transaction)
        .await?;
        let deleted = sqlx::query!("DELETE FROM memo_change WHERE is_deleted AND changed_at < ?", before)
            .execute(&mut *transaction)
            .await?
            .rows_affected();
        transaction.commit().await?;
        Ok(deleted)
    }
}

/// Notes since when the files are in no text whose pages are gone.
async fn detach_files(connection: &mut MySqlConnection, space_id: &str) -> sqlx::Result<()> {
    sqlx::query!(
        "UPDATE memo_file SET detached_at = NOW(3)
         WHERE space_id = ? AND detached_at IS NULL AND NOT EXISTS (SELECT 1 FROM memo_file_page WHERE memo_file_page.file_id = memo_file.id)",
        space_id
    )
    .execute(connection)
    .await?;
    Ok(())
}

fn to_uuids(ids: &[String]) -> Vec<Uuid> {
    ids.iter().filter_map(|id| Uuid::parse_str(id).ok()).collect()
}
