use std::sync::Arc;

use axum::{
    Router,
    extract::{Request, State},
    middleware::{Next, from_fn_with_state},
    response::Response,
    routing::{delete, get, patch, post},
};
use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::MySqlPool;

use crate::{
    AppState,
    access::{self, Action, Resource},
    error::{AppError, Result},
    extract::{CurrentUser, Id, ValidJson, ValidQuery},
    rate_limit::RateLimits,
    response::Success,
    time::Timestamp,
};

pub fn router(state: AppState) -> Router<AppState> {
    let limited = Router::new()
        .route("/comments", post(create))
        .route("/comments/{id}", patch(update))
        .route_layer(from_fn_with_state(state, limit_writes));

    Router::new()
        .route("/comments", get(list))
        .route("/comments/{id}", delete(remove))
        .merge(limited)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Comment {
    comment_id: i32,
    post_id: i32,
    user_id: String,
    user_name: String,
    user_image: Option<String>,
    comment: String,
    updated_at: Timestamp,
    created_at: Timestamp,
    /// Whether the author keeps the comment secret or a moderator has hidden it.
    is_hide: bool,
    is_moderated: bool,
    /// Whether the author keeps the comment secret, whatever a moderator does. Only the two of them learn this.
    #[serde(skip_serializing_if = "Option::is_none")]
    is_secret: Option<bool>,
    /// Whether the text is left out, because the reader may not see it.
    is_masked: bool,
    /// Whether whoever wrote the comment also writes posts.
    is_author: bool,
}

#[derive(Serialize)]
pub struct CommentList {
    comments: Vec<Comment>,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct CommentQuery {
    #[garde(range(min = 1))]
    post_id: i32,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct NewComment {
    post_id: i32,
    #[garde(length(chars, min = 1, max = 5000))]
    comment: String,
    #[serde(default)]
    is_hide: bool,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct CommentChanges {
    #[garde(inner(length(chars, min = 1, max = 5000)))]
    comment: Option<String>,
    is_hide: Option<bool>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatedComment {
    comment_id: i32,
    comment: Comment,
    /// All comments on the post, as in the list of posts.
    comment_count: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangedComment {
    success: bool,
    post_id: i32,
    comment: Comment,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemovedComment {
    success: bool,
    post_id: i32,
}

/// Limits how fast users may write. Moderators are trusted.
pub async fn limit_writes(user: CurrentUser, State(limits): State<Arc<RateLimits>>, mut request: Request, next: Next) -> Response {
    let is_moderator = user.can(Resource::Comment, Action::Write);
    let client = user.0.id.clone();
    request.extensions_mut().insert(user);
    if is_moderator {
        return next.run(request).await;
    }
    let per_minute = limits.comments_per_minute.count(&client);
    let per_day = limits.comments_per_day.count(&client);
    per_minute.stricter(per_day).enforce(request, next).await
}

/// Whether comments on a post may be read, and whether new ones are accepted.
struct Discussion {
    is_open: bool,
}

/// Finds the discussion of a post that is public. Those who may read every post take part everywhere.
async fn discussion(database: &MySqlPool, post_id: i32, sees_all_posts: bool) -> Result<Discussion> {
    sqlx::query_as!(
        Discussion,
        r#"
        SELECT isComment AS "is_open: bool"
        FROM posts
        WHERE postId = ? AND (? OR (isPublished AND NOT isHide AND published_at <= ?))
        "#,
        post_id,
        sees_all_posts,
        Timestamp::now()
    )
    .fetch_optional(database)
    .await?
    .ok_or(AppError::BlogPostNotFound)
}

/// Loads the comments on a post, or only one of them, as somebody gets to see them.
async fn read_comments(
    database: &MySqlPool,
    post_id: i32,
    comment_id: Option<i32>,
    reader: Option<&CurrentUser>,
) -> sqlx::Result<Vec<Comment>> {
    let rows = sqlx::query!(
        r#"
        SELECT comments.commentId AS comment_id, comments.postId AS post_id, comments.userId AS user_id,
               COALESCE(user.name, '') AS "user_name!", user.image AS "user_image?", user.role AS "user_role?", comments.comment,
               comments.updated_at, comments.created_at, comments.isHide AS "is_secret: bool",
               comments.moderated_at IS NOT NULL AS "is_moderated!: bool"
        FROM comments
        LEFT JOIN user ON user.id = comments.userId
        WHERE comments.postId = ? AND comments.commentId = COALESCE(?, comments.commentId)
        ORDER BY comments.created_at DESC, comments.commentId DESC
        "#,
        post_id,
        comment_id
    )
    .fetch_all(database)
    .await?;
    let is_moderator = reader.is_some_and(|reader| reader.can(Resource::Comment, Action::Read));
    let comments = rows.into_iter().map(|row| {
        let is_hide = row.is_secret || row.is_moderated;
        let is_own = reader.is_some_and(|reader| reader.0.id == row.user_id);
        let sees_everything = is_moderator || is_own;
        let is_masked = is_hide && !sees_everything;
        Comment {
            comment_id: row.comment_id,
            post_id: row.post_id,
            user_id: row.user_id,
            user_name: row.user_name,
            user_image: row.user_image,
            comment: if is_masked { String::new() } else { row.comment },
            updated_at: row.updated_at,
            created_at: row.created_at,
            is_hide,
            is_moderated: row.is_moderated,
            is_secret: sees_everything.then_some(row.is_secret),
            is_masked,
            is_author: access::allows(row.user_role.as_deref(), Resource::Post, Action::Write),
        }
    });
    Ok(comments.collect())
}

/// Loads a comment that the reader has just written.
async fn read_comment(database: &MySqlPool, post_id: i32, comment_id: i32, reader: &CurrentUser) -> Result<Comment> {
    let comments = read_comments(database, post_id, Some(comment_id), Some(reader)).await?;
    comments.into_iter().next().ok_or(AppError::BlogCommentNotFound)
}

pub async fn list(
    user: Option<CurrentUser>,
    State(database): State<MySqlPool>,
    ValidQuery(CommentQuery { post_id }): ValidQuery<CommentQuery>,
) -> Result<Success<CommentList>> {
    let is_moderator = user.as_ref().is_some_and(|user| user.can(Resource::Comment, Action::Read));
    let ((), comments) = tokio::try_join!(
        async {
            match discussion(&database, post_id, is_moderator).await {
                Err(AppError::BlogPostNotFound) if is_moderator => Ok(()),
                result => result.map(drop),
            }
        },
        async { Ok(read_comments(&database, post_id, None, user.as_ref()).await?) }
    )?;
    Ok(Success(CommentList { comments }))
}

pub async fn create(
    user: CurrentUser,
    State(database): State<MySqlPool>,
    ValidJson(new): ValidJson<NewComment>,
) -> Result<Success<CreatedComment>> {
    if !discussion(&database, new.post_id, user.can(Resource::Post, Action::Read))
        .await?
        .is_open
    {
        return Err(AppError::Forbidden);
    }
    let now = Timestamp::now();
    let inserted = sqlx::query!(
        "INSERT INTO comments (postId, userId, comment, isHide, updated_at, created_at) VALUES (?, ?, ?, ?, ?, ?)",
        new.post_id,
        user.0.id,
        new.comment,
        new.is_hide,
        now,
        now
    )
    .execute(&database)
    .await?;
    let comment_id = i32::try_from(inserted.last_insert_id()).expect("commentId is an INT column");
    let (comment, comment_count) = tokio::try_join!(read_comment(&database, new.post_id, comment_id, &user), async {
        let count = sqlx::query_scalar!("SELECT COUNT(*) FROM comments WHERE postId = ?", new.post_id);
        Ok(count.fetch_one(&database).await?)
    })?;
    Ok(Success(CreatedComment {
        comment_id,
        comment,
        comment_count,
    }))
}

/// Finds the post of a comment that the user wrote. Comments on posts that are not public cannot be changed.
async fn own_comment(database: &MySqlPool, id: i32, user: &CurrentUser) -> Result<i32> {
    sqlx::query_scalar!(
        "
        SELECT comments.postId
        FROM comments
        JOIN posts ON posts.postId = comments.postId
        WHERE comments.commentId = ? AND comments.userId = ?
          AND (? OR (posts.isPublished AND NOT posts.isHide AND posts.published_at <= ?))
        ",
        id,
        user.0.id,
        user.can(Resource::Post, Action::Read),
        Timestamp::now()
    )
    .fetch_optional(database)
    .await?
    .ok_or(AppError::BlogCommentNotFound)
}

/// Changes a comment. The time only changes with the text, because readers see when it was edited.
///
/// The form of the blog starts with `isHide` as the list has it and sends it back with the text. While a moderator hides the comment
/// that is always true, so together with a text it says nothing about what the author wants and the setting stays as it was.
pub async fn update(
    user: CurrentUser,
    State(database): State<MySqlPool>,
    Id(id): Id,
    ValidJson(changes): ValidJson<CommentChanges>,
) -> Result<Success<ChangedComment>> {
    let post_id = own_comment(&database, id, &user).await?;
    let may_be_sent_back = changes.comment.is_some() && changes.is_hide == Some(true);
    // MySQL assigns from the left, so the text is compared before it changes.
    sqlx::query!(
        "
        UPDATE comments
        SET updated_at = IF(COALESCE(?, comment) COLLATE utf8mb4_0900_bin = comment, updated_at, ?),
            comment = COALESCE(?, comment),
            isHide = IF(? AND moderated_at IS NOT NULL, isHide, COALESCE(?, isHide))
        WHERE commentId = ?
        ",
        changes.comment,
        Timestamp::now(),
        changes.comment,
        may_be_sent_back,
        changes.is_hide,
        id
    )
    .execute(&database)
    .await?;
    let comment = read_comment(&database, post_id, id, &user).await?;
    Ok(Success(ChangedComment {
        success: true,
        post_id,
        comment,
    }))
}

pub async fn remove(user: CurrentUser, State(database): State<MySqlPool>, Id(id): Id) -> Result<Success<RemovedComment>> {
    let post_id = own_comment(&database, id, &user).await?;
    sqlx::query!("DELETE FROM comments WHERE commentId = ?", id)
        .execute(&database)
        .await?;
    Ok(Success(RemovedComment { success: true, post_id }))
}
