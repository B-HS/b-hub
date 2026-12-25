use axum::{Router, extract::State, routing::get};
use serde::Serialize;

use super::Visibility;
use crate::{
    AppState,
    access::{action, resource},
    blog::{Blog, DeletedPost, PostChanges, PostCounts, PostEditor, PostOverview, WrittenPost},
    error::Result,
    extract::{Id, Permitted, ValidJson},
    response::Success,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/posts", get(posts))
        .route("/posts/counts", get(post_counts))
        .route("/posts/{id}", get(post).patch(hide_post).delete(remove_post))
}

#[derive(Serialize)]
struct Posts {
    posts: Vec<PostOverview>,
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
