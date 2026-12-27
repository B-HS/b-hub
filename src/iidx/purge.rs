//! Deletes the pictures that no profile and no post shows anymore. Posts come and go without telling the storage.

use chrono::TimeDelta;
use serde::Serialize;
use sqlx::{AssertSqlSafe, query_scalar};

use super::{Iidx, error::Result};
use crate::time::Timestamp;

/// How long a new picture may wait until somebody publishes the post that it is for.
const GRACE: TimeDelta = TimeDelta::days(7);
const DELETED_AT_ONCE: u32 = 100;

/// Holds for a `file` that nothing shows. Every column with keys or addresses of pictures has to be here, or pictures that are in use are
/// deleted. Posts are searched for the name of the file, because an address can be written in more than one way.
const IS_UNUSED: &str = "
    NOT EXISTS (SELECT 1 FROM iidx_profile AS profile WHERE profile.avatar_key = file.`key`)
    AND NOT EXISTS (SELECT 1 FROM iidx_post AS post WHERE post.content LIKE CONCAT('%', SUBSTRING_INDEX(file.`key`, '/', -1), '%'))";

/// Which pictures a purge has found and deleted.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Purged {
    scanned: usize,
    /// The keys of those that were deleted, or that would be if this was only a preview.
    deleted: Vec<String>,
}

impl Iidx {
    /// Deletes old pictures that nothing shows, a limited number at a time. This is for the scheduler. What fails is left to the next time.
    pub async fn purge_pictures(&self) -> Result<Purged> {
        self.require_file_storage()?;
        let found = self.find_unused(DELETED_AT_ONCE).await?;
        let scanned = found.len();
        let mut deleted = Vec::new();
        for key in found {
            match self.purge(&key).await {
                Ok(true) => deleted.push(key),
                Ok(false) => {}
                Err(error) => tracing::warn!(%error, code = error.code(), key, "a picture that nothing shows could not be deleted"),
            }
        }
        Ok(Purged { scanned, deleted })
    }

    /// Lists all pictures that [`Self::purge_pictures`] would delete if it ran again and again. This changes nothing.
    pub async fn preview_picture_purge(&self) -> Result<Purged> {
        let deleted = self.find_unused(u32::MAX).await?;
        Ok(Purged {
            scanned: deleted.len(),
            deleted,
        })
    }

    /// The keys of old pictures that nothing shows, from the oldest.
    async fn find_unused(&self, limit: u32) -> sqlx::Result<Vec<String>> {
        let sql = format!(
            "SELECT file.`key` FROM iidx_file AS file WHERE file.created_at < ? AND {IS_UNUSED} ORDER BY file.created_at, file.`key` LIMIT ?"
        );
        query_scalar(AssertSqlSafe(sql))
            .bind(Timestamp::now() - GRACE)
            .bind(limit)
            .fetch_all(&self.services.database)
            .await
    }

    /// Deletes a picture unless something shows it by now, and returns whether it did. If the file cannot be deleted, its record stays.
    async fn purge(&self, key: &str) -> Result<bool> {
        let mut transaction = self.services.database.begin().await?;
        let sql = format!("SELECT file.`key` FROM iidx_file AS file WHERE file.`key` = ? AND {IS_UNUSED} FOR UPDATE OF file");
        let unused: Option<String> = query_scalar(AssertSqlSafe(sql)).bind(key).fetch_optional(&mut *transaction).await?;
        if unused.is_none() {
            return Ok(false);
        }
        self.delete_stored(key).await?;
        sqlx::query!("DELETE FROM iidx_file WHERE `key` = ?", key)
            .execute(&mut *transaction)
            .await?;
        transaction.commit().await?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use sqlx::{AssertSqlSafe, raw_sql};

    use crate::iidx::testing::{ADMIN, FakeStorage, IidxServer, OWNER};

    fn key(number: u8, purpose: &str) -> String {
        format!("{purpose}/0c000000-0000-4000-8000-{number:012}.png")
    }

    #[tokio::test]
    async fn deletes_only_what_nothing_shows() {
        let storage = FakeStorage::breaking("board/0c000000-0000-4000-8000-000000000005.png");
        let server = IidxServer::start_with("iidx_purge", Some(storage.start().await)).await;
        let run = async |sql: String| raw_sql(AssertSqlSafe(sql)).execute(server.database()).await.unwrap();
        let add = async |number: u8, purpose: &str, days: u8| {
            let key = key(number, purpose);
            run(format!(
                "INSERT INTO iidx_file (`key`, owner_id, purpose, content_type, size, created_at)
                 VALUES ('{key}', '{OWNER}', '{purpose}', 'image/png', 10, NOW(3) - INTERVAL {days} DAY)"
            ))
            .await;
            key
        };
        let shown = add(1, "board", 8).await;
        let encoded = add(2, "board", 8).await;
        let unused = add(3, "board", 9).await;
        let new = add(4, "board", 6).await;
        let broken = add(5, "board", 8).await;
        let avatar = add(6, "avatar", 8).await;
        let old_avatar = add(7, "avatar", 8).await;
        let encoded_name = encoded.replace('/', "%2F");
        for (id, content) in [
            (1, format!("<img src=\"/api/files/{shown}\">")),
            (2, format!("<img src=\"/_next/image?url=%2Fapi%2Ffiles%2F{encoded_name}&w=640\">")),
        ] {
            run(format!(
                "INSERT INTO iidx_post (id, author_id, kind, title, content, created_at, updated_at)
                 VALUES ('0d000000-0000-4000-8000-00000000000{id}', '{ADMIN}', 'free', '제목', '{content}', NOW(3), NOW(3))"
            ))
            .await;
        }
        run(format!(
            "UPDATE iidx_profile SET avatar_key = '{avatar}' WHERE account_id = '{OWNER}'"
        ))
        .await;

        let sorted = |mut keys: Vec<String>| {
            keys.sort_unstable();
            keys
        };
        let preview = server.iidx().preview_picture_purge().await.unwrap();
        let expected = sorted(vec![unused.clone(), broken.clone(), old_avatar.clone()]);
        assert_eq!((preview.scanned, sorted(preview.deleted)), (3, expected));
        assert_eq!(storage.deleted(), Vec::<String>::new());

        let purged = server.iidx().purge_pictures().await.unwrap();
        let gone = sorted(vec![unused, old_avatar]);
        assert_eq!((purged.scanned, sorted(purged.deleted)), (3, gone.clone()));
        assert_eq!(storage.deleted(), gone);
        let left: Vec<String> = sqlx::query_scalar("SELECT `key` FROM iidx_file WHERE `key` LIKE '%/0c%'")
            .fetch_all(server.database())
            .await
            .unwrap();
        assert_eq!(sorted(left), sorted(vec![shown, encoded, new, broken, avatar]));
        server.stop().await;

        // Records are kept while nobody can delete the files.
        let server = IidxServer::start("iidx_purge_unavailable").await;
        assert!(server.iidx().purge_pictures().await.is_err());
        server.stop().await;
    }
}
