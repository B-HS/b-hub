use garde::Validate;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::LIMIT_WINDOW;
use crate::{
    error::retry_locked,
    iidx::{
        Iidx,
        account::lock_account,
        error::{IidxError, Result},
        extract::IidxViewer,
        page::{Pagination, offset},
        profile::{Person, ensure_profile},
    },
    javascript::text::{deserialize_trimmed, excerpt},
    time::Timestamp,
};

const PAGE_SIZE: u32 = 30;
const MAX_LENGTH: usize = 1000;
const MAX_EXCERPT_LENGTH: usize = 80;
/// How many comments somebody may write within the window of the limits.
const MAX_RECENT: i64 = 20;

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct NewComment {
    #[serde(deserialize_with = "deserialize_trimmed")]
    #[garde(length(chars, min = 1, max = MAX_LENGTH))]
    content: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Comment {
    id: String,
    author: Person,
    content: String,
    created_at: Timestamp,
    can_delete: bool,
}

#[derive(Debug, Serialize)]
pub struct CommentList {
    comments: Vec<Comment>,
    pagination: Pagination,
}

/// What somebody else wrote about a post of whoever asks.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommentOnMine {
    id: String,
    post_id: String,
    post_title: String,
    author: Person,
    excerpt: String,
    created_at: Timestamp,
}

struct Row {
    id: String,
    author_id: String,
    content: String,
    created_at: Timestamp,
    handle: String,
    name: String,
    avatar_key: Option<String>,
    is_public: bool,
}

fn can_delete(viewer: &IidxViewer, author_id: &str) -> bool {
    viewer.is_admin || viewer.account.id == author_id
}

impl Row {
    fn show(self, viewer: Option<&IidxViewer>) -> Comment {
        Comment {
            can_delete: viewer.is_some_and(|viewer| can_delete(viewer, &self.author_id)),
            id: self.id,
            author: Person::new(self.handle, self.name, self.avatar_key.as_deref(), self.is_public),
            content: self.content,
            created_at: self.created_at,
        }
    }
}

impl Iidx {
    /// Lists the comments on a post, the last one first, without those of people whom the viewer blocked.
    pub async fn comments(&self, viewer: Option<&IidxViewer>, post_id: &str, page: u64) -> Result<CommentList> {
        let database = &self.services.database;
        let viewer_id = viewer.map(|viewer| viewer.account.id.as_str());
        let post = sqlx::query_scalar!("SELECT id FROM iidx_post WHERE id = ?", post_id);
        if post.fetch_optional(database).await?.is_none() {
            return Err(IidxError::PostNotFound);
        }
        let rows = sqlx::query_as!(
            Row,
            r#"SELECT comment.id, comment.author_id, comment.content, comment.created_at,
                   profile.handle, account.name, profile.avatar_key, profile.is_public AS "is_public: bool"
               FROM iidx_comment comment JOIN iidx_account account ON account.id = comment.author_id
               JOIN iidx_profile profile ON profile.account_id = comment.author_id
               WHERE comment.post_id = ? AND NOT EXISTS (SELECT 1 FROM iidx_block WHERE blocker_id = ? AND blocked_id = comment.author_id)
               ORDER BY comment.created_at DESC, comment.id DESC LIMIT ? OFFSET ?"#,
            post_id,
            viewer_id,
            PAGE_SIZE,
            offset(page, PAGE_SIZE)
        );
        let rows = rows.fetch_all(database).await?;
        let total = sqlx::query_scalar!(
            "SELECT COUNT(*) FROM iidx_comment comment JOIN iidx_profile profile ON profile.account_id = comment.author_id
             WHERE comment.post_id = ? AND NOT EXISTS (SELECT 1 FROM iidx_block WHERE blocker_id = ? AND blocked_id = comment.author_id)",
            post_id,
            viewer_id
        );
        Ok(CommentList {
            comments: rows.into_iter().map(|row| row.show(viewer)).collect(),
            pagination: Pagination::new(page, PAGE_SIZE, total.fetch_one(database).await?),
        })
    }

    pub async fn add_comment(&self, author: &IidxViewer, post_id: &str, new: &NewComment) -> Result<Comment> {
        let id = Uuid::new_v4().to_string();
        retry_locked(|| self.try_add_comment(&author.account.id, post_id, &id, &new.content)).await??;
        let comment = self.comment(&id).await?.ok_or(IidxError::PostNotFound)?;
        Ok(comment.show(Some(author)))
    }

    async fn try_add_comment(&self, author_id: &str, post_id: &str, id: &str, content: &str) -> sqlx::Result<Result<()>> {
        let mut transaction = self.services.database.begin().await?;
        if !lock_account(&mut transaction, author_id).await? {
            return Ok(Err(IidxError::AuthRequired));
        }
        let now = Timestamp::now();
        let recent = sqlx::query_scalar!(
            "SELECT COUNT(*) FROM iidx_comment WHERE author_id = ? AND created_at >= ?",
            author_id,
            now - LIMIT_WINDOW
        );
        if recent.fetch_one(&mut *transaction).await? >= MAX_RECENT {
            return Ok(Err(IidxError::TooManyPosts));
        }
        ensure_profile(&mut transaction, author_id).await?;
        let counted = sqlx::query!("UPDATE iidx_post SET comment_count = comment_count + 1 WHERE id = ?", post_id);
        if counted.execute(&mut *transaction).await?.rows_affected() == 0 {
            return Ok(Err(IidxError::PostNotFound));
        }
        sqlx::query!(
            "INSERT INTO iidx_comment (id, post_id, author_id, content, created_at) VALUES (?, ?, ?, ?, ?)",
            id,
            post_id,
            author_id,
            content,
            now
        )
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(Ok(()))
    }

    async fn comment(&self, id: &str) -> sqlx::Result<Option<Row>> {
        sqlx::query_as!(
            Row,
            r#"SELECT comment.id, comment.author_id, comment.content, comment.created_at,
                   profile.handle, account.name, profile.avatar_key, profile.is_public AS "is_public: bool"
               FROM iidx_comment comment JOIN iidx_account account ON account.id = comment.author_id
               JOIN iidx_profile profile ON profile.account_id = comment.author_id WHERE comment.id = ?"#,
            id
        )
        .fetch_optional(&self.services.database)
        .await
    }

    pub async fn delete_comment(&self, viewer: &IidxViewer, id: &str) -> Result<()> {
        let comment = self.comment(id).await?.ok_or(IidxError::CommentNotFound)?;
        if !can_delete(viewer, &comment.author_id) {
            return Err(IidxError::Forbidden);
        }
        if retry_locked(|| self.try_delete_comment(id)).await? {
            Ok(())
        } else {
            Err(IidxError::CommentNotFound)
        }
    }

    /// Returns whether the comment was still there. Whoever deletes the post locks it before its comments, so this does the same.
    async fn try_delete_comment(&self, id: &str) -> sqlx::Result<bool> {
        let mut transaction = self.services.database.begin().await?;
        let post_id = sqlx::query_scalar!(
            "SELECT id FROM iidx_post WHERE id = (SELECT post_id FROM iidx_comment WHERE id = ?) FOR UPDATE",
            id
        );
        let Some(post_id) = post_id.fetch_optional(&mut *transaction).await? else {
            return Ok(false);
        };
        let deleted = sqlx::query!("DELETE FROM iidx_comment WHERE id = ?", id);
        if deleted.execute(&mut *transaction).await?.rows_affected() == 0 {
            return Ok(false);
        }
        sqlx::query!(
            "UPDATE iidx_post SET comment_count = GREATEST(comment_count - 1, 0) WHERE id = ?",
            post_id
        )
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(true)
    }

    pub(super) async fn comments_on_mine(&self, account_id: &str) -> Result<Vec<CommentOnMine>> {
        let rows = sqlx::query!(
            r#"SELECT comment.id, comment.post_id, post.title, comment.content, comment.created_at,
                   profile.handle, account.name, profile.avatar_key, profile.is_public AS "is_public: bool"
               FROM iidx_comment comment JOIN iidx_post post ON post.id = comment.post_id
               JOIN iidx_account account ON account.id = comment.author_id
               JOIN iidx_profile profile ON profile.account_id = comment.author_id
               WHERE post.author_id = ? AND comment.author_id <> ?
                   AND NOT EXISTS (SELECT 1 FROM iidx_block WHERE blocker_id = ? AND blocked_id = comment.author_id)
               ORDER BY comment.created_at DESC, comment.id DESC LIMIT 8"#,
            account_id,
            account_id,
            account_id
        );
        let rows = rows.fetch_all(&self.services.database).await?.into_iter();
        let comments = rows.map(|row| CommentOnMine {
            id: row.id,
            post_id: row.post_id,
            post_title: row.title,
            author: Person::new(row.handle, row.name, row.avatar_key.as_deref(), row.is_public),
            excerpt: excerpt(&row.content, MAX_EXCERPT_LENGTH),
            created_at: row.created_at,
        });
        Ok(comments.collect())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{extract::parse_json, golden, testing::assert_agreed};

    #[test]
    fn accepts_what_the_original_accepts() {
        for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/iidx/comment-input.json")) {
            let read = parse_json::<NewComment>(input.to_string().as_bytes()).ok();
            assert_eq!(output, json!(read.map(|new| new.content)), "{input}");
        }
    }

    #[test]
    fn keeps_to_the_limits_that_the_sites_know() {
        assert_agreed("iidx.commentLength", MAX_LENGTH);
    }
}
