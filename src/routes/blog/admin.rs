use axum::{
    Router,
    extract::State,
    routing::{delete, get, patch},
};
use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::MySqlPool;

use crate::{
    AppState,
    access::{action, resource},
    blog::{
        Blog, DeletedPost, PostChanges, PostCounts, PostEditor, PostOverview, SiteLinkReplacement, SiteLinks, SiteSettings,
        SiteSettingsReplacement, WrittenPost,
    },
    error::{AppError, Result},
    extract::{Id, Permitted, ValidJson},
    response::Success,
    time::Timestamp,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/users", get(users))
        .route("/users/{id}", delete(remove_user))
        .route("/posts", get(posts))
        .route("/posts/counts", get(post_counts))
        .route("/posts/{id}", get(post).patch(hide_post).delete(remove_post))
        .route("/comments", get(comments))
        .route("/comments/{id}", patch(hide_comment).delete(remove_comment))
        .route("/site-links", get(site_links).put(replace_site_links))
        .route("/site-settings", get(site_settings).put(replace_site_settings))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UserOverview {
    id: String,
    name: String,
    email: String,
    image: Option<String>,
    role: Option<String>,
    created_at: Timestamp,
    /// Posts do not record their author.
    posts_count: i64,
    comments_count: i64,
}

#[derive(Serialize)]
struct Users {
    users: Vec<UserOverview>,
}

#[derive(Serialize)]
struct Posts {
    posts: Vec<PostOverview>,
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
struct DeletedUser {
    id: String,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
struct Visibility {
    is_hide: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ChangedComment {
    comment_id: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    is_hide: Option<bool>,
    post_id: i32,
}

async fn users(_: Permitted<resource::User, action::List>, State(database): State<MySqlPool>) -> Result<Success<Users>> {
    let users = sqlx::query_as!(
        UserOverview,
        r#"
        SELECT user.id, user.name, user.email, user.image, user.role, user.created_at, 0 AS "posts_count!",
               COUNT(comments.commentId) AS comments_count
        FROM user
        LEFT JOIN comments ON comments.userId = user.id
        GROUP BY user.id
        ORDER BY user.created_at DESC
        "#
    )
    .fetch_all(&database)
    .await?;
    Ok(Success(Users { users }))
}

async fn remove_user(
    _: Permitted<resource::User, action::Delete>,
    State(database): State<MySqlPool>,
    Id(id): Id<String>,
) -> Result<Success<DeletedUser>> {
    sqlx::query!("DELETE FROM user WHERE id = ?", id).execute(&database).await?;
    Ok(Success(DeletedUser { id }))
}

async fn posts(_: Permitted<resource::Post, action::Read>, State(blog): State<Blog>) -> Result<Success<Posts>> {
    let posts = blog.post_overviews().await?;
    Ok(Success(Posts { posts }))
}

async fn post_counts(_: Permitted<resource::Post, action::Read>, State(blog): State<Blog>) -> Result<Success<PostCounts>> {
    Ok(Success(blog.count_posts().await?))
}

async fn post(_: Permitted<resource::Post, action::Read>, State(blog): State<Blog>, Id(id): Id) -> Result<Success<PostEditor>> {
    blog.post_editor(id).await.map(Success)
}

async fn remove_post(_: Permitted<resource::Post, action::Delete>, State(blog): State<Blog>, Id(id): Id) -> Result<Success<DeletedPost>> {
    blog.delete_post(id).await.map(Success)
}

async fn hide_post(
    _: Permitted<resource::Post, action::Write>,
    State(blog): State<Blog>,
    Id(id): Id,
    ValidJson(Visibility { is_hide }): ValidJson<Visibility>,
) -> Result<Success<WrittenPost>> {
    blog.update_post(id, PostChanges::hide(is_hide)).await.map(Success)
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

async fn site_links(_: Permitted<resource::Site, action::Read>, State(blog): State<Blog>) -> Result<Success<SiteLinks>> {
    blog.site_links_for_admin().await.map(Success)
}

async fn replace_site_links(
    _: Permitted<resource::Site, action::Write>,
    State(blog): State<Blog>,
    ValidJson(replacement): ValidJson<SiteLinkReplacement>,
) -> Result<Success<SiteLinks>> {
    blog.replace_site_links(replacement).await.map(Success)
}

async fn site_settings(_: Permitted<resource::Site, action::Read>, State(blog): State<Blog>) -> Result<Success<SiteSettings>> {
    blog.site_settings_for_admin().await.map(Success)
}

async fn replace_site_settings(
    _: Permitted<resource::Site, action::Write>,
    State(blog): State<Blog>,
    ValidJson(replacement): ValidJson<SiteSettingsReplacement>,
) -> Result<Success<SiteSettings>> {
    blog.replace_site_settings(replacement).await.map(Success)
}
