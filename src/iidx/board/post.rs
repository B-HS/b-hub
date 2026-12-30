use garde::Validate;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use uuid::Uuid;

use super::{LIMIT_WINDOW, comment::CommentOnMine, content};
use crate::{
    error::{AppError, retry_locked},
    iidx::{
        Iidx,
        account::lock_account,
        error::{IidxError, Result},
        extract::IidxViewer,
        page::{Pagination, offset},
        profile::{Person, ensure_profile},
        text::deserialize_name,
    },
    javascript::text::deserialize_trimmed,
    time::Timestamp,
};

const PAGE_SIZE: u32 = 20;
const MAX_TITLE_LENGTH: usize = 100;
/// How many posts somebody may write within the window of the limits.
const MAX_RECENT: i64 = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
enum Kind {
    /// Only administrators write these, and every one of them may edit them.
    Notice,
    General,
}

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct NewPost {
    #[serde(deserialize_with = "deserialize_name")]
    #[garde(skip)]
    kind: Kind,
    #[serde(deserialize_with = "deserialize_trimmed")]
    #[garde(length(chars, min = 1, max = MAX_TITLE_LENGTH))]
    title: String,
    #[garde(skip)]
    content: Map<String, Value>,
}

/// What may change about a post.
#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    #[serde(deserialize_with = "deserialize_trimmed")]
    #[garde(length(chars, min = 1, max = MAX_TITLE_LENGTH))]
    title: String,
    #[garde(skip)]
    content: Map<String, Value>,
}

/// A post without its text. Whom the account of its author belongs to stays here.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Summary {
    id: String,
    kind: Kind,
    title: String,
    author: Person,
    comment_count: i32,
    created_at: Timestamp,
    updated_at: Timestamp,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Post {
    #[serde(flatten)]
    summary: Summary,
    content: Map<String, Value>,
    can_edit: bool,
    can_delete: bool,
}

#[derive(Debug, Serialize)]
pub struct PostList {
    /// The last few, on every page.
    notices: Vec<Summary>,
    posts: Vec<Summary>,
    pagination: Pagination,
}

/// What happened to the posts of somebody.
#[derive(Debug, Serialize)]
pub struct Activity {
    posts: Vec<Summary>,
    comments: Vec<CommentOnMine>,
}

/// A post that search engines may find.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListedPost {
    id: String,
    updated_at: Timestamp,
}

struct Row {
    id: String,
    kind: Kind,
    title: String,
    comment_count: i32,
    created_at: Timestamp,
    updated_at: Timestamp,
    handle: String,
    name: String,
    avatar_key: Option<String>,
    is_public: bool,
}

/// What decides who may change a post.
struct Ownership {
    kind: Kind,
    author_id: String,
}

impl From<Row> for Summary {
    fn from(row: Row) -> Self {
        Self {
            id: row.id,
            kind: row.kind,
            title: row.title,
            author: Person::new(row.handle, row.name, row.avatar_key.as_deref(), row.is_public),
            comment_count: row.comment_count,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

impl Ownership {
    fn can_edit(&self, viewer: &IidxViewer) -> bool {
        match self.kind {
            Kind::Notice => viewer.is_admin,
            Kind::General => viewer.account.id == self.author_id,
        }
    }

    fn can_delete(&self, viewer: &IidxViewer) -> bool {
        viewer.is_admin || self.can_edit(viewer)
    }
}

/// Reads posts together with who wrote them. The rest of the statement says which.
macro_rules! posts {
    ($rest:literal $(, $value:expr)*) => {
        sqlx::query_as!(
            Row,
            r#"SELECT post.id, post.kind AS "kind: Kind", post.title, post.comment_count, post.created_at, post.updated_at,
                   profile.handle, account.name, profile.avatar_key, profile.is_public AS "is_public: bool"
               FROM iidx_post post JOIN iidx_account account ON account.id = post.author_id
               JOIN iidx_profile profile ON profile.account_id = post.author_id "# + $rest
            $(, $value)*
        )
    };
}

impl Iidx {
    /// Lists the posts, the last one first. Those of people whom the viewer blocked are left out, except for notices.
    pub async fn posts(&self, viewer: Option<&IidxViewer>, page: u64) -> Result<PostList> {
        let database = &self.services.database;
        let viewer_id = viewer.map(|viewer| viewer.account.id.as_str());
        let notices = posts!("WHERE post.kind = 'notice' ORDER BY post.created_at DESC, post.id DESC LIMIT 5");
        let notices = notices.fetch_all(database).await?;
        let posts = posts!(
            "WHERE post.kind = 'general' AND NOT EXISTS (SELECT 1 FROM iidx_block WHERE blocker_id = ? AND blocked_id = post.author_id)
             ORDER BY post.created_at DESC, post.id DESC LIMIT ? OFFSET ?",
            viewer_id,
            PAGE_SIZE,
            offset(page, PAGE_SIZE)
        );
        let posts = posts.fetch_all(database).await?;
        let total = sqlx::query_scalar!(
            "SELECT COUNT(*) FROM iidx_post post JOIN iidx_profile profile ON profile.account_id = post.author_id
             WHERE post.kind = 'general' AND NOT EXISTS (SELECT 1 FROM iidx_block WHERE blocker_id = ? AND blocked_id = post.author_id)",
            viewer_id
        );
        Ok(PostList {
            notices: notices.into_iter().map(Into::into).collect(),
            posts: posts.into_iter().map(Into::into).collect(),
            pagination: Pagination::new(page, PAGE_SIZE, total.fetch_one(database).await?),
        })
    }

    /// Shows a post, also one of somebody whom the viewer blocked.
    pub async fn post(&self, viewer: Option<&IidxViewer>, id: &str) -> Result<Post> {
        let database = &self.services.database;
        let row = posts!("WHERE post.id = ?", id).fetch_optional(database).await?;
        let summary = row.ok_or(IidxError::PostNotFound)?.into();
        let stored = sqlx::query!("SELECT content, author_id FROM iidx_post WHERE id = ?", id);
        let stored = stored.fetch_optional(database).await?.ok_or(IidxError::PostNotFound)?;
        let Summary { kind, .. } = summary;
        let ownership = Ownership {
            kind,
            author_id: stored.author_id,
        };
        Ok(Post {
            summary,
            content: serde_json::from_str(&stored.content).map_err(AppError::from)?,
            can_edit: viewer.is_some_and(|viewer| ownership.can_edit(viewer)),
            can_delete: viewer.is_some_and(|viewer| ownership.can_delete(viewer)),
        })
    }

    async fn ownership(&self, id: &str) -> Result<Ownership> {
        let ownership = sqlx::query_as!(
            Ownership,
            r#"SELECT kind AS "kind: Kind", author_id FROM iidx_post WHERE id = ?"#,
            id
        );
        let ownership = ownership.fetch_optional(&self.services.database).await?;
        ownership.ok_or(IidxError::PostNotFound)
    }

    pub async fn publish(&self, author: &IidxViewer, new: NewPost) -> Result<Post> {
        let NewPost { kind, title, content } = new;
        if kind == Kind::Notice && !author.is_admin {
            return Err(IidxError::Forbidden);
        }
        let content = content::check(content).await?;
        let id = Uuid::new_v4().to_string();
        retry_locked(|| self.try_publish(&author.account.id, &id, kind, &title, &content)).await??;
        self.post(Some(author), &id).await
    }

    async fn try_publish(&self, author_id: &str, id: &str, kind: Kind, title: &str, content: &str) -> sqlx::Result<Result<()>> {
        let mut transaction = self.services.database.begin().await?;
        if !lock_account(&mut transaction, author_id).await? {
            return Ok(Err(IidxError::AuthRequired));
        }
        let now = Timestamp::now();
        let recent = sqlx::query_scalar!(
            "SELECT COUNT(*) FROM iidx_post WHERE author_id = ? AND created_at >= ?",
            author_id,
            now - LIMIT_WINDOW
        );
        if recent.fetch_one(&mut *transaction).await? >= MAX_RECENT {
            return Ok(Err(IidxError::TooManyPosts));
        }
        ensure_profile(&mut transaction, author_id).await?;
        sqlx::query!(
            "INSERT INTO iidx_post (id, author_id, kind, title, content, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
            id,
            author_id,
            kind,
            title,
            content,
            now,
            now
        )
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(Ok(()))
    }

    pub async fn edit_post(&self, editor: &IidxViewer, id: &str, edit: Edit) -> Result<Post> {
        if !self.ownership(id).await?.can_edit(editor) {
            return Err(IidxError::Forbidden);
        }
        let content = content::check(edit.content).await?;
        retry_locked(|| {
            let edited = sqlx::query!(
                "UPDATE iidx_post SET title = ?, content = ?, updated_at = ? WHERE id = ?",
                edit.title,
                content,
                Timestamp::now(),
                id
            );
            edited.execute(&self.services.database)
        })
        .await?;
        self.post(Some(editor), id).await
    }

    /// Deletes a post with its comments. The pictures stay, because other posts may show them.
    pub async fn delete_post(&self, viewer: &IidxViewer, id: &str) -> Result<()> {
        if !self.ownership(id).await?.can_delete(viewer) {
            return Err(IidxError::Forbidden);
        }
        let deleted = retry_locked(|| sqlx::query!("DELETE FROM iidx_post WHERE id = ?", id).execute(&self.services.database)).await?;
        if deleted.rows_affected() > 0 {
            Ok(())
        } else {
            Err(IidxError::PostNotFound)
        }
    }

    /// Shows somebody their last posts, and what others wrote about any of them.
    pub async fn activity(&self, account_id: &str) -> Result<Activity> {
        let posts = posts!(
            "WHERE post.author_id = ? ORDER BY post.created_at DESC, post.id DESC LIMIT 5",
            account_id
        );
        let posts = posts.fetch_all(&self.services.database).await?;
        Ok(Activity {
            posts: posts.into_iter().map(Into::into).collect(),
            comments: self.comments_on_mine(account_id).await?,
        })
    }

    pub(in crate::iidx) async fn listed_posts(&self, limit: u32) -> sqlx::Result<Vec<ListedPost>> {
        sqlx::query_as!(
            ListedPost,
            "SELECT post.id, post.updated_at FROM iidx_post post JOIN iidx_profile profile ON profile.account_id = post.author_id
             ORDER BY post.updated_at DESC, post.id DESC LIMIT ?",
            limit
        )
        .fetch_all(&self.services.database)
        .await
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{extract::parse_json, golden, testing::assert_agreed};

    #[test]
    fn accepts_what_the_original_accepts() {
        for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/iidx/post-input.json")) {
            let body = input.to_string();
            let new = parse_json::<NewPost>(body.as_bytes()).ok().map(|new| new.title);
            let edit = parse_json::<Edit>(body.as_bytes()).ok().map(|edit| edit.title);
            assert_eq!(output, json!([new, edit]), "{input}");
        }
    }

    #[test]
    fn keeps_to_the_limits_that_the_sites_know() {
        assert_agreed("iidx.postTitleLength", MAX_TITLE_LENGTH);
    }
}
