use axum::{
    Router,
    extract::State,
    routing::{get, patch},
};
use serde::Serialize;
use sqlx::MySqlPool;

use super::Visibility;
use crate::{
    AppState,
    access::{action, resource},
    error::{AppError, Result},
    extract::{Id, Permitted, ValidJson},
    response::Success,
    time::Timestamp,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/comments", get(comments))
        .route("/comments/{id}", patch(hide_comment).delete(remove_comment))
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
struct ChangedComment {
    comment_id: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    is_hide: Option<bool>,
    post_id: i32,
}

async fn comments(_: Permitted<resource::Comment, action::Read>, State(database): State<MySqlPool>) -> Result<Success<Comments>> {
    let comments = sqlx::query_as!(
        CommentOverview,
        r#"
        SELECT comments.commentId AS comment_id, comments.postId AS post_id, COALESCE(posts.title, '') AS "post_title!",
               comments.userId AS user_id, COALESCE(user.name, '') AS "user_name!", comments.comment,
               comments.isHide AS "is_hide: bool", comments.created_at
        FROM comments
        LEFT JOIN posts ON posts.postId = comments.postId
        LEFT JOIN user ON user.id = comments.userId
        ORDER BY comments.created_at DESC
        "#
    )
    .fetch_all(&database)
    .await?;
    Ok(Success(Comments { comments }))
}

async fn post_of_comment(database: &MySqlPool, id: i32) -> Result<i32> {
    sqlx::query_scalar!("SELECT postId FROM comments WHERE commentId = ?", id)
        .fetch_optional(database)
        .await?
        .ok_or(AppError::BlogCommentNotFound)
}

async fn hide_comment(
    _: Permitted<resource::Comment, action::Write>,
    State(database): State<MySqlPool>,
    Id(id): Id,
    ValidJson(Visibility { is_hide }): ValidJson<Visibility>,
) -> Result<Success<ChangedComment>> {
    let post_id = post_of_comment(&database, id).await?;
    sqlx::query!(
        "UPDATE comments SET isHide = ?, updated_at = ? WHERE commentId = ?",
        is_hide,
        Timestamp::now(),
        id
    )
    .execute(&database)
    .await?;
    Ok(Success(ChangedComment {
        comment_id: id,
        is_hide: Some(is_hide),
        post_id,
    }))
}

async fn remove_comment(
    _: Permitted<resource::Comment, action::Delete>,
    State(database): State<MySqlPool>,
    Id(id): Id,
) -> Result<Success<ChangedComment>> {
    let post_id = post_of_comment(&database, id).await?;
    sqlx::query!("DELETE FROM comments WHERE commentId = ?", id)
        .execute(&database)
        .await?;
    Ok(Success(ChangedComment {
        comment_id: id,
        is_hide: None,
        post_id,
    }))
}
