use std::sync::Arc;

use axum::{
    extract::{Request, State},
    http::{
        HeaderValue,
        header::{CACHE_CONTROL, CONTENT_TYPE},
    },
    middleware::Next,
    response::{IntoResponse, Response},
};
use garde::Validate;
use serde::{Deserialize, Serialize};

use crate::{
    access::{Action, Resource, action, resource},
    blog::{
        Audience, Blog, ContentRevision, DiscardedDraft, FeedPost, NewPost, PostChanges, PostDetail, PostFilter, PostItem, Publication,
        SavedDraft, StoredDraft, UnpublishedPost, WrittenPost,
    },
    error::Result,
    extract::{CurrentUser, ForwardedFor, Id, Permitted, ValidJson, ValidQuery},
    rate_limit::RateLimits,
    response::{Page, Success},
};

const SEARCH_PATH: &str = "blog:search";

#[derive(Deserialize, Validate)]
pub struct FeedQuery {
    #[garde(inner(range(min = 1, max = 5000)))]
    limit: Option<u32>,
}

#[derive(Serialize)]
pub struct Feed {
    posts: Vec<FeedPost>,
}

fn audience(user: Option<&CurrentUser>) -> Audience {
    if user.is_some_and(|user| user.can(Resource::Post, Action::Read)) {
        Audience::Admin
    } else {
        Audience::Public
    }
}

/// Searching reads every post, so visitors may only do it every now and then.
pub async fn limit_searches(
    user: Option<CurrentUser>,
    State(limits): State<Arc<RateLimits>>,
    ValidQuery(filter): ValidQuery<PostFilter>,
    client: ForwardedFor,
    mut request: Request,
    next: Next,
) -> Response {
    let is_admin = audience(user.as_ref()) == Audience::Admin;
    if let Some(user) = user {
        request.extensions_mut().insert(user);
    }
    if filter.keyword().is_none() || is_admin {
        return next.run(request).await;
    }
    let usage = limits.blog_search.count(&format!("{}:{SEARCH_PATH}", client.address()));
    usage.enforce(request, next).await
}

pub async fn list(
    user: Option<CurrentUser>,
    State(blog): State<Blog>,
    ValidQuery(filter): ValidQuery<PostFilter>,
) -> Result<Page<PostItem>> {
    let (items, total) = blog.posts(&filter, audience(user.as_ref())).await?;
    Ok(Page {
        items,
        page: filter.page,
        limit: filter.limit,
        total,
    })
}

pub async fn feed(State(blog): State<Blog>, ValidQuery(query): ValidQuery<FeedQuery>) -> Result<Success<Feed>> {
    let posts = blog.feed(query.limit).await?;
    Ok(Success(Feed { posts }))
}

pub async fn show(user: Option<CurrentUser>, State(blog): State<Blog>, Id(id): Id) -> Result<Success<PostDetail>> {
    blog.post(id, audience(user.as_ref())).await.map(Success)
}

pub async fn create(
    _: Permitted<resource::Post, action::Write>,
    State(blog): State<Blog>,
    ValidJson(post): ValidJson<NewPost>,
) -> Result<Success<WrittenPost>> {
    blog.create_post(post).await.map(Success)
}

pub async fn update(
    _: Permitted<resource::Post, action::Write>,
    State(blog): State<Blog>,
    Id(id): Id,
    ValidJson(changes): ValidJson<PostChanges>,
) -> Result<Success<WrittenPost>> {
    blog.update_post(id, changes).await.map(Success)
}

pub async fn save_draft(
    _: Permitted<resource::Post, action::Write>,
    State(blog): State<Blog>,
    Id(id): Id,
    ValidJson(draft): ValidJson<SavedDraft>,
) -> Result<Success<StoredDraft>> {
    blog.save_draft(id, draft).await.map(Success)
}

pub async fn discard_draft(
    _: Permitted<resource::Post, action::Write>,
    State(blog): State<Blog>,
    Id(id): Id,
) -> Result<Success<DiscardedDraft>> {
    blog.discard_draft(id).await.map(Success)
}

pub async fn publish(
    _: Permitted<resource::Post, action::Write>,
    State(blog): State<Blog>,
    Id(id): Id,
    ValidJson(publication): ValidJson<Publication>,
) -> Result<Success<WrittenPost>> {
    blog.publish_post(id, publication).await.map(Success)
}

pub async fn unpublish(
    _: Permitted<resource::Post, action::Write>,
    State(blog): State<Blog>,
    Id(id): Id,
    ValidJson(content): ValidJson<ContentRevision>,
) -> Result<Success<UnpublishedPost>> {
    blog.unpublish_post(id, content).await.map(Success)
}

/// The picture that other sites show next to a link to a post.
pub async fn cover(Id(id): Id, State(blog): State<Blog>) -> Result<impl IntoResponse> {
    let headers = [
        (CONTENT_TYPE, HeaderValue::from_static("image/png")),
        (CACHE_CONTROL, HeaderValue::from_static("public, max-age=3600")),
    ];
    Ok((headers, blog.cover(id).await?))
}
