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
    access::{Action, Resource},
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
    is_hide: bool,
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
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WrittenComment {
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

pub async fn list(
    user: Option<CurrentUser>,
    State(database): State<MySqlPool>,
    ValidQuery(CommentQuery { post_id }): ValidQuery<CommentQuery>,
) -> Result<Success<CommentList>> {
    let is_moderator = user.as_ref().is_some_and(|user| user.can(Resource::Comment, Action::Read));
    let user_id = user.map(|user| user.0.id);
    let comments = sqlx::query_as!(
        Comment,
        r#"
        SELECT comments.commentId AS comment_id, comments.postId AS post_id, comments.userId AS user_id,
               COALESCE(user.name, '') AS "user_name!", user.image AS "user_image?", comments.comment,
               comments.updated_at, comments.created_at, comments.isHide AS "is_hide: bool"
        FROM comments
        LEFT JOIN user ON user.id = comments.userId
        WHERE comments.postId = ?
        ORDER BY comments.created_at DESC, comments.commentId DESC
        "#,
        post_id
    );
    let ((), mut comments) = tokio::try_join!(
        async {
            match discussion(&database, post_id, is_moderator).await {
                Err(AppError::BlogPostNotFound) if is_moderator => Ok(()),
                result => result.map(drop),
            }
        },
        async { Ok(comments.fetch_all(&database).await?) }
    )?;
    for comment in &mut comments {
        if comment.is_hide && !is_moderator && Some(&comment.user_id) != user_id.as_ref() {
            comment.comment.clear();
        }
    }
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
    Ok(Success(CreatedComment {
        comment_id: i32::try_from(inserted.last_insert_id()).expect("commentId is an INT column"),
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

pub async fn update(
    user: CurrentUser,
    State(database): State<MySqlPool>,
    Id(id): Id,
    ValidJson(changes): ValidJson<CommentChanges>,
) -> Result<Success<WrittenComment>> {
    let post_id = own_comment(&database, id, &user).await?;
    sqlx::query!(
        "UPDATE comments SET comment = COALESCE(?, comment), isHide = COALESCE(?, isHide), updated_at = ? WHERE commentId = ?",
        changes.comment,
        changes.is_hide,
        Timestamp::now(),
        id
    )
    .execute(&database)
    .await?;
    Ok(Success(WrittenComment { success: true, post_id }))
}

pub async fn remove(user: CurrentUser, State(database): State<MySqlPool>, Id(id): Id) -> Result<Success<WrittenComment>> {
    let post_id = own_comment(&database, id, &user).await?;
    sqlx::query!("DELETE FROM comments WHERE commentId = ?", id)
        .execute(&database)
        .await?;
    Ok(Success(WrittenComment { success: true, post_id }))
}
