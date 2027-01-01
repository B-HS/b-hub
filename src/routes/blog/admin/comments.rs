use axum::{
    Router,
    extract::State,
    response::{IntoResponse, Response},
    routing::{get, patch},
};
use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, MySqlPool};

use crate::{
    AppState,
    access::{action, resource},
    error::{AppError, Result},
    extract::{Id, Permitted, Reason, ValidJson, ValidQuery},
    listing::{Listing, MAX_LIMIT, Paging, default_limit},
    response::Success,
    time::Timestamp,
};

/// Comments that their author keeps secret or that a moderator has hidden.
const IS_HIDDEN: &str = "(comments.isHide OR comments.moderated_at IS NOT NULL)";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/comments", get(comments))
        .route("/comments/{id}", patch(hide_comment).delete(remove_comment))
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
struct Visibility {
    is_hide: bool,
}

/// Which comments to list. Without any of this, all of them are listed as they always were.
#[derive(Debug, Default, PartialEq, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
struct CommentFilter {
    q: Option<String>,
    post_id: Option<i32>,
    user_id: Option<String>,
    is_hide: Option<bool>,
    #[garde(inner(range(min = 1)))]
    page: Option<u32>,
    #[garde(inner(range(min = 1, max = MAX_LIMIT)))]
    limit: Option<u32>,
}

#[derive(FromRow, Serialize)]
#[serde(rename_all = "camelCase")]
struct CommentItem {
    comment_id: i32,
    post_id: i32,
    /// Missing when the post is gone.
    post_title: Option<String>,
    user_id: String,
    user_name: String,
    /// Missing when the user is gone.
    user_email: Option<String>,
    comment: String,
    is_hide: bool,
    is_moderated: bool,
    /// Whether the author keeps the comment secret, which a moderator cannot change.
    is_secret: bool,
    created_at: Timestamp,
    updated_at: Timestamp,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CommentOverview {
    comment_id: i32,
    post_id: i32,
    post_title: String,
    user_id: String,
    user_name: String,
    comment: String,
    is_hide: bool,
    created_at: Timestamp,
}

#[derive(Serialize)]
struct Comments {
    comments: Vec<CommentOverview>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ModeratedComment {
    comment_id: i32,
    /// Still true after a moderator shows a comment again that its author keeps secret.
    is_hide: bool,
    is_moderated: bool,
    post_id: i32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RemovedComment {
    comment_id: i32,
    post_id: i32,
}

async fn comments(
    _: Permitted<resource::Comment, action::Read>,
    State(database): State<MySqlPool>,
    ValidQuery(filter): ValidQuery<CommentFilter>,
) -> Result<Response> {
    let Some(page) = filter.page else {
        if filter != CommentFilter::default() {
            return Err(AppError::invalid_field("page", Reason::Required));
        }
        return Ok(Success(all_comments(&database).await?).into_response());
    };
    let columns = format!(
        "comments.commentId AS comment_id, comments.postId AS post_id, posts.title AS post_title, comments.userId AS user_id, \
         COALESCE(user.name, '') AS user_name, user.email AS user_email, comments.comment, {IS_HIDDEN} AS is_hide, \
         comments.moderated_at IS NOT NULL AS is_moderated, comments.isHide AS is_secret, comments.created_at, comments.updated_at"
    );
    let listing = Listing {
        columns: &columns,
        from: "comments LEFT JOIN posts ON posts.postId = comments.postId LEFT JOIN user ON user.id = comments.userId",
        order: "comments.created_at DESC, comments.commentId DESC",
    };
    let paging = Paging::new(page, filter.limit.unwrap_or(default_limit()));
    let comments = listing.page::<CommentItem>(&database, paging, |conditions| {
        conditions.contains(&["comments.comment"], filter.q.as_deref());
        conditions.equals("comments.postId", filter.post_id);
        conditions.equals("comments.userId", filter.user_id.clone());
        conditions.equals(IS_HIDDEN, filter.is_hide);
    });
    Ok(comments.await?.into_response())
}

async fn all_comments(database: &MySqlPool) -> sqlx::Result<Comments> {
    let comments = sqlx::query_as!(
        CommentOverview,
        r#"
        SELECT comments.commentId AS comment_id, comments.postId AS post_id, COALESCE(posts.title, '') AS "post_title!",
               comments.userId AS user_id, COALESCE(user.name, '') AS "user_name!", comments.comment,
               comments.isHide OR comments.moderated_at IS NOT NULL AS "is_hide!: bool", comments.created_at
        FROM comments
        LEFT JOIN posts ON posts.postId = comments.postId
        LEFT JOIN user ON user.id = comments.userId
        ORDER BY comments.created_at DESC
        "#
    )
    .fetch_all(database)
    .await?;
    Ok(Comments { comments })
}

/// Hides a comment or shows it again. What its author has chosen stays as it is, and so does the time of the last edit.
async fn hide_comment(
    _: Permitted<resource::Comment, action::Write>,
    State(database): State<MySqlPool>,
    Id(id): Id,
    ValidJson(Visibility { is_hide }): ValidJson<Visibility>,
) -> Result<Success<ModeratedComment>> {
    sqlx::query!(
        "UPDATE comments SET moderated_at = IF(?, COALESCE(moderated_at, ?), NULL) WHERE commentId = ?",
        is_hide,
        Timestamp::now(),
        id
    )
    .execute(&database)
    .await?;
    sqlx::query_as!(
        ModeratedComment,
        r#"
        SELECT commentId AS comment_id, isHide OR moderated_at IS NOT NULL AS "is_hide!: bool",
               moderated_at IS NOT NULL AS "is_moderated!: bool", postId AS post_id
        FROM comments
        WHERE commentId = ?
        "#,
        id
    )
    .fetch_optional(&database)
    .await?
    .map(Success)
    .ok_or(AppError::BlogCommentNotFound)
}

async fn remove_comment(
    _: Permitted<resource::Comment, action::Delete>,
    State(database): State<MySqlPool>,
    Id(id): Id,
) -> Result<Success<RemovedComment>> {
    let post_id = sqlx::query_scalar!("SELECT postId FROM comments WHERE commentId = ?", id)
        .fetch_optional(&database)
        .await?
        .ok_or(AppError::BlogCommentNotFound)?;
    sqlx::query!("DELETE FROM comments WHERE commentId = ?", id)
        .execute(&database)
        .await?;
    Ok(Success(RemovedComment { comment_id: id, post_id }))
}
