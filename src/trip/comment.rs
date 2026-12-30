use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
    iter::successors,
};

use chrono::TimeDelta;
use serde::Serialize;
use serde_json::Value;
use sqlx::{FromRow, MySqlConnection, query, query_as, query_scalar};
use uuid::Uuid;

use super::{
    Result, Trip, TripError,
    board::BoardKind,
    error::retry,
    input::{Checked, Fields, Input, Issue},
    point::{revoke_acceptance, reward_acceptance, reward_answer},
    post::post_not_found,
    profile::Author,
    record::comparable,
};
use crate::{error::AppError, time::Timestamp};

const MAX_LENGTH: usize = 2000;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NewComment {
    /// The comment that this one replies to.
    parent_id: Option<String>,
    body: String,
}

/// A comment as a visitor sees it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Comment {
    id: String,
    post_id: String,
    parent_id: Option<String>,
    author: Author,
    /// Missing when the comment was deleted.
    body: Option<String>,
    is_accepted: bool,
    is_deleted: bool,
    created_at: Timestamp,
    /// When the author last changed the text, if they ever did.
    #[serde(skip_serializing_if = "Option::is_none")]
    edited_at: Option<Timestamp>,
}

/// What an author replaces the text of their comment with.
#[derive(Debug)]
pub struct CommentText(String);

#[derive(Debug, Serialize)]
pub struct CommentId {
    id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommentPlace {
    id: String,
    post_id: String,
}

#[derive(FromRow)]
struct CommentRow {
    id: String,
    post_id: String,
    parent_id: Option<String>,
    body: String,
    is_accepted: bool,
    deleted_at: Option<Timestamp>,
    created_at: Timestamp,
    /// Only a new text changes this.
    updated_at: Timestamp,
    /// Whether the visitor has blocked the author.
    is_blocked: bool,
    #[sqlx(flatten)]
    author: Author,
}

struct LockedPost {
    author_id: String,
    board_id: String,
    accepted_comment_id: Option<String>,
    is_deleted: bool,
}

struct StoredComment {
    id: String,
    post_id: String,
    author_id: String,
}

/// What became of a comment that was to be removed.
pub struct Removal {
    pub post_id: String,
    /// Whether it was still there.
    is_new: bool,
}

fn comment_not_found() -> TripError {
    TripError::not_found("error.commentNotFound")
}

fn read_text(fields: Fields<'_>) -> Checked<String> {
    fields.text_or(
        "body",
        1..=MAX_LENGTH,
        Issue("validation.commentRequired"),
        Issue("validation.commentTooLong"),
    )
}

impl Input for NewComment {
    fn read(value: &Value) -> Checked<Self> {
        let fields = Fields::of(value)?;
        Ok(Self {
            parent_id: fields.optional_uuid("parentId")?.as_deref().map(comparable),
            body: read_text(fields)?,
        })
    }
}

impl Input for CommentText {
    fn read(value: &Value) -> Checked<Self> {
        read_text(Fields::of(value)?).map(Self)
    }
}

impl Trip {
    /// Lists the comments of a post: first those on the post itself from the latest, then the replies from the oldest.
    pub async fn comments(&self, post_id: &str, viewer_id: Option<&str>) -> Result<Vec<Comment>> {
        let post = self.visible_post(post_id, viewer_id).await?;
        let rows = query_as(
            "SELECT comment.id, comment.post_id, comment.parent_id, comment.body, comment.is_accepted, comment.deleted_at, comment.created_at,
                    comment.updated_at, comment.author_id IN (SELECT blocked_id FROM trip_user_block WHERE blocker_id = ?) AS is_blocked,
                    author.user_id AS author_id, author.name AS author_name, author.username AS author_username, author.image AS author_image
             FROM trip_comment AS comment JOIN trip_profile AS author ON author.user_id = comment.author_id
             WHERE comment.post_id = ? ORDER BY comment.created_at, comment.id",
        );
        let rows = rows.bind(viewer_id).bind(post.id).fetch_all(self.database()).await?;
        Ok(project(rows))
    }

    /// Adds a comment, or a reply to one that is no reply itself, because the site only shows two levels.
    pub async fn create_comment(&self, post_id: &str, author_id: &str, new: &NewComment) -> Result<CommentId> {
        let post_id = self.visible_post(post_id, Some(author_id)).await?.id;
        retry(async || {
            let mut transaction = self.database().begin().await?;
            let post = lock_post(&mut transaction, &post_id).await?;
            if post.is_deleted {
                return Err(post_not_found());
            }
            if let Some(parent_id) = &new.parent_id {
                query!(
                    "SELECT id FROM trip_comment WHERE id = ? AND post_id = ? AND parent_id IS NULL AND deleted_at IS NULL",
                    parent_id,
                    post_id
                )
                .fetch_optional(&mut *transaction)
                .await?
                .ok_or_else(|| TripError::not_found("error.parentCommentNotFound"))?;
            }
            let (id, now) = (Uuid::new_v4().to_string(), Timestamp::now());
            query!(
                "INSERT INTO trip_comment (id, post_id, author_id, parent_id, body, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
                id,
                post_id,
                author_id,
                new.parent_id,
                new.body,
                now,
                now
            )
            .execute(&mut *transaction)
            .await?;
            count_comments(&mut transaction, &post_id).await?;
            if new.parent_id.is_none() && post.author_id != author_id && is_question(&mut transaction, &post.board_id).await? {
                reward_answer(&mut transaction, author_id, &post_id).await?;
            }
            transaction.commit().await?;
            Ok(CommentId { id })
        })
        .await
    }

    /// Accepts a comment as the answer to a question. Only whoever asked may do that, and only with what others have written.
    pub async fn accept_comment(&self, post_id: &str, comment_id: &str, user_id: &str) -> Result<CommentId> {
        let found = query!(
            r#"SELECT comment.id, comment.author_id, comment.parent_id, comment.is_accepted AS "is_accepted: bool",
                      post.id AS post_id, post.author_id AS asked_by, board.kind AS "board_kind: BoardKind"
               FROM trip_comment AS comment JOIN trip_post AS post ON post.id = comment.post_id JOIN trip_board AS board ON board.id = post.board_id
               WHERE comment.id = ? AND post.id = ? AND comment.deleted_at IS NULL AND post.deleted_at IS NULL"#,
            comment_id,
            post_id
        );
        let found = found.fetch_optional(self.database()).await?.ok_or_else(comment_not_found)?;
        let is_answer = found.board_kind == BoardKind::Qna && found.parent_id.is_none() && found.author_id != found.asked_by;
        if !is_answer || found.asked_by != user_id || found.is_accepted {
            return Err(AppError::Forbidden.into());
        }
        retry(async || {
            let mut transaction = self.database().begin().await?;
            accept(&mut transaction, &found.post_id, &found.id).await?;
            transaction.commit().await?;
            Ok(())
        })
        .await?;
        Ok(CommentId { id: found.id })
    }

    /// Replaces the text of a comment. Nobody but its author may do that, not even an administrator.
    pub async fn update_comment(&self, comment_id: &str, user_id: &str, text: &CommentText) -> Result<CommentPlace> {
        let comment = query!(
            "SELECT comment.id, comment.post_id, comment.author_id, comment.body, comment.created_at
             FROM trip_comment AS comment JOIN trip_post AS post ON post.id = comment.post_id
             WHERE comment.id = ? AND comment.deleted_at IS NULL AND post.deleted_at IS NULL",
            comment_id
        );
        let comment = comment.fetch_optional(self.database()).await?.ok_or_else(comment_not_found)?;
        if comment.author_id != user_id {
            return Err(AppError::Forbidden.into());
        }
        if comment.body != text.0 {
            // The time tells that the text is another one, however soon it was changed.
            let now = Timestamp::now().max(comment.created_at + TimeDelta::milliseconds(1));
            let updated = query!(
                "UPDATE trip_comment SET body = ?, updated_at = ? WHERE id = ? AND deleted_at IS NULL",
                text.0,
                now,
                comment.id
            );
            if updated.execute(self.database()).await?.rows_affected() == 0 {
                return Err(comment_not_found());
            }
        }
        Ok(CommentPlace {
            id: comment.id,
            post_id: comment.post_id,
        })
    }

    /// Deletes a comment for its author or an administrator.
    pub async fn delete_comment(&self, comment_id: &str, user_id: &str, is_admin: bool) -> Result<CommentPlace> {
        let comment = query!(
            "SELECT id, author_id FROM trip_comment WHERE id = ? AND deleted_at IS NULL",
            comment_id
        );
        let comment = comment.fetch_optional(self.database()).await?.ok_or_else(comment_not_found)?;
        if comment.author_id != user_id && !is_admin {
            return Err(AppError::Forbidden.into());
        }
        let removal = retry(async || {
            let mut transaction = self.database().begin().await?;
            let removal = remove_comment(&mut transaction, &comment.id, Timestamp::now()).await?;
            transaction.commit().await?;
            Ok(removal)
        })
        .await?;
        let removal = removal.filter(|removal| removal.is_new).ok_or_else(comment_not_found)?;
        Ok(CommentPlace {
            id: comment.id,
            post_id: removal.post_id,
        })
    }
}

/// Turns the stored comments of a post, from the oldest, into what a visitor sees. Those of people they blocked are left out. One that was
/// deleted stays without its text as long as there is a reply below it. Whatever is below a reply is shown next to it.
fn project(rows: Vec<CommentRow>) -> Vec<Comment> {
    let parents: HashMap<&str, Option<&str>> = rows.iter().map(|row| (row.id.as_str(), row.parent_id.as_deref())).collect();
    let above = |row: &CommentRow| -> Vec<String> {
        let ancestors = successors(row.parent_id.as_deref(), |id| parents.get(id).copied().flatten());
        ancestors.take(parents.len()).map(str::to_owned).collect()
    };
    let is_live = |row: &&CommentRow| !row.is_blocked && row.deleted_at.is_none();
    let answered: HashSet<String> = rows.iter().filter(is_live).flat_map(above).collect();
    let tops: HashMap<String, String> = rows.iter().filter_map(|row| Some((row.id.clone(), above(row).pop()?))).collect();

    let shown = rows
        .into_iter()
        .filter(|row| !row.is_blocked && (row.deleted_at.is_none() || answered.contains(&row.id)));
    let (mut on_post, replies): (Vec<_>, Vec<_>) = shown.partition(|row| row.parent_id.is_none());
    on_post.sort_by_key(|row| Reverse(row.created_at));
    let comments = on_post.into_iter().chain(replies).map(|row| {
        let is_deleted = row.deleted_at.is_some();
        Comment {
            parent_id: tops.get(&row.id).cloned(),
            id: row.id,
            post_id: row.post_id,
            author: row.author,
            body: (!is_deleted).then_some(row.body),
            is_accepted: !is_deleted && row.is_accepted,
            is_deleted,
            created_at: row.created_at,
            edited_at: Some(row.updated_at).filter(|updated_at| !is_deleted && *updated_at > row.created_at),
        }
    });
    comments.collect()
}

/// Makes other changes to the comments of a post wait. This comes before every lock on a comment.
async fn lock_post(connection: &mut MySqlConnection, post_id: &str) -> Result<LockedPost> {
    let post = query!(
        "SELECT author_id, board_id, accepted_comment_id, deleted_at FROM trip_post WHERE id = ? FOR UPDATE",
        post_id
    );
    let post = post.fetch_optional(connection).await?.ok_or_else(post_not_found)?;
    Ok(LockedPost {
        author_id: post.author_id,
        board_id: post.board_id,
        accepted_comment_id: post.accepted_comment_id,
        is_deleted: post.deleted_at.is_some(),
    })
}

async fn find_comment(connection: &mut MySqlConnection, comment_id: &str) -> sqlx::Result<Option<StoredComment>> {
    query_as!(
        StoredComment,
        "SELECT id, post_id, author_id FROM trip_comment WHERE id = ?",
        comment_id
    )
    .fetch_optional(connection)
    .await
}

async fn is_question(connection: &mut MySqlConnection, board_id: &str) -> sqlx::Result<bool> {
    let kind = query_scalar!(r#"SELECT kind AS "kind: BoardKind" FROM trip_board WHERE id = ?"#, board_id);
    Ok(kind.fetch_optional(connection).await? == Some(BoardKind::Qna))
}

/// Counts with a lock, which sees comments that were added since the transaction began to read.
async fn count_comments(connection: &mut MySqlConnection, post_id: &str) -> sqlx::Result<()> {
    let count = query_scalar!(
        r#"SELECT COUNT(*) AS "count: i32" FROM trip_comment WHERE post_id = ? AND deleted_at IS NULL FOR UPDATE"#,
        post_id
    );
    let count = count.fetch_one(&mut *connection).await?;
    query!("UPDATE trip_post SET comment_count = ? WHERE id = ?", count, post_id)
        .execute(connection)
        .await?;
    Ok(())
}

async fn accept(connection: &mut MySqlConnection, post_id: &str, comment_id: &str) -> Result<()> {
    let post = lock_post(connection, post_id).await?;
    if post.is_deleted {
        return Err(post_not_found());
    }
    // Somebody may have clicked twice.
    if post.accepted_comment_id.as_deref() == Some(comment_id) {
        return Ok(());
    }
    let author_id = query_scalar!("SELECT author_id FROM trip_comment WHERE id = ? AND deleted_at IS NULL", comment_id);
    let author_id = author_id.fetch_optional(&mut *connection).await?.ok_or_else(comment_not_found)?;
    let previous = match &post.accepted_comment_id {
        Some(previous_id) => find_comment(connection, previous_id).await?,
        None => None,
    };
    if let Some(previous) = previous {
        revoke_acceptance(connection, &previous.author_id, &previous.id).await?;
        query!("UPDATE trip_comment SET is_accepted = FALSE WHERE id = ?", previous.id)
            .execute(&mut *connection)
            .await?;
    }
    reward_acceptance(connection, &author_id, comment_id).await?;
    query!("UPDATE trip_comment SET is_accepted = TRUE WHERE id = ?", comment_id)
        .execute(&mut *connection)
        .await?;
    query!("UPDATE trip_post SET accepted_comment_id = ? WHERE id = ?", comment_id, post_id)
        .execute(connection)
        .await?;
    Ok(())
}

/// Marks a comment as deleted at a time and takes back what it brought its author by being accepted. One that is deleted already keeps
/// its time. There is no removal without such a comment.
pub async fn remove_comment(connection: &mut MySqlConnection, comment_id: &str, deleted_at: Timestamp) -> Result<Option<Removal>> {
    let Some(comment) = find_comment(connection, comment_id).await? else {
        return Ok(None);
    };
    let post = lock_post(connection, &comment.post_id).await?;
    let removed = query!(
        "UPDATE trip_comment SET deleted_at = ?, is_accepted = FALSE WHERE id = ? AND deleted_at IS NULL",
        deleted_at,
        comment.id
    );
    let removed = removed.execute(&mut *connection).await?;
    if post.accepted_comment_id.as_ref() == Some(&comment.id) {
        revoke_acceptance(connection, &comment.author_id, &comment.id).await?;
        query!("UPDATE trip_post SET accepted_comment_id = NULL WHERE id = ?", comment.post_id)
            .execute(&mut *connection)
            .await?;
    }
    count_comments(connection, &comment.post_id).await?;
    Ok(Some(Removal {
        post_id: comment.post_id,
        is_new: removed.rows_affected() > 0,
    }))
}

/// Brings back a comment that was deleted at exactly that time, and returns its post. It does not become the accepted one again.
pub async fn restore_comment(connection: &mut MySqlConnection, comment_id: &str, deleted_at: Timestamp) -> Result<Option<String>> {
    let Some(comment) = find_comment(connection, comment_id).await? else {
        return Ok(None);
    };
    lock_post(connection, &comment.post_id).await?;
    query!(
        "UPDATE trip_comment SET deleted_at = NULL WHERE id = ? AND deleted_at = ?",
        comment.id,
        deleted_at
    )
    .execute(&mut *connection)
    .await?;
    count_comments(connection, &comment.post_id).await?;
    Ok(Some(comment.post_id))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{golden, testing::assert_agreed};

    fn row(value: &Value, blocked: &Value) -> CommentRow {
        let text = |value: &Value| value.as_str().map(str::to_owned);
        let time = |value: &Value| value.as_str().map(|time| time.parse().unwrap());
        let author = &value["author"];
        CommentRow {
            id: text(&value["id"]).unwrap(),
            post_id: text(&value["postId"]).unwrap(),
            parent_id: text(&value["parentId"]),
            body: text(&value["body"]).unwrap(),
            is_accepted: value["isAccepted"].as_bool().unwrap(),
            deleted_at: time(&value["deletedAt"]),
            created_at: time(&value["createdAt"]).unwrap(),
            updated_at: time(&value["createdAt"]).unwrap(),
            is_blocked: blocked.as_array().unwrap().contains(&author["id"]),
            author: Author {
                id: text(&author["id"]).unwrap(),
                name: text(&author["name"]).unwrap(),
                username: text(&author["username"]),
                image: None,
            },
        }
    }

    #[test]
    fn shows_comments_like_the_original() {
        for (input, expected) in golden::cases(include_str!("../../tools/compare/golden/trip/comments.json")) {
            let rows = input["rows"].as_array().unwrap().iter();
            let rows = rows.map(|value| row(value, &input["blocked"])).collect();
            assert_eq!(json!(project(rows)), expected, "{input}");
        }
    }

    #[test]
    fn keeps_to_the_limits_that_the_sites_know() {
        assert_agreed("trip.commentLength", MAX_LENGTH);
    }
}
