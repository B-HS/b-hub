use std::sync::Arc;

use axum::{
    Router,
    extract::{MatchedPath, Request, State},
    http::{
        HeaderValue, StatusCode,
        header::{CACHE_CONTROL, CONTENT_TYPE},
    },
    middleware::{Next, from_fn_with_state},
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use garde::Validate;
use serde::{Deserialize, Serialize};

use crate::{
    AppState,
    access::{Action, Resource, action, resource},
    blog::{
        Audience, BasedOn, Blog, DiscardedDraft, EditedContent, FeedPost, FoundPost, NewPost, PostChanges, PostContent, PostDetail,
        PostFacets, PostFilter, PostItem, Publication, StoredDraft, UnpublishedPost, WrittenPost,
    },
    error::Result,
    extract::{CurrentUser, ForwardedFor, Id, Permitted, ValidJson, ValidParts, ValidQuery},
    rate_limit::{RateLimits, client_key},
    response::{Page, Success},
};

const DEFAULT_RELATED: u32 = 4;

pub fn router(state: AppState) -> Router<AppState> {
    Router::new()
        .route(
            "/posts",
            get(list).layer(from_fn_with_state(state.clone(), limit_searches)).post(create),
        )
        .route("/posts/facets", get(facets).layer(from_fn_with_state(state, limit_searches)))
        .route("/posts/feed", get(feed))
        .route("/posts/{id}", get(show).put(update))
        .route("/posts/{id}/related", get(related))
        .route("/posts/{id}/thumbnail", get(cover))
        .route("/posts/{id}/view", post(visit))
        .route("/posts/{id}/draft", put(save_draft).delete(discard_draft))
        .route("/posts/{id}/publish", post(publish))
        .route("/posts/{id}/unpublish", post(unpublish))
}

#[derive(Deserialize, Validate)]
pub struct FeedQuery {
    #[garde(inner(range(min = 1, max = 5000)))]
    limit: Option<u32>,
}

#[derive(Serialize)]
pub struct Feed {
    posts: Vec<FeedPost>,
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct DetailQuery {
    /// Sites that report views on their own turn this off.
    #[serde(default = "yes")]
    track: bool,
}

fn yes() -> bool {
    true
}

#[derive(Deserialize, Validate)]
pub struct RelatedQuery {
    #[serde(default = "default_related")]
    #[garde(range(min = 1, max = 10))]
    limit: u32,
}

fn default_related() -> u32 {
    DEFAULT_RELATED
}

#[derive(Serialize)]
pub struct RelatedPosts {
    posts: Vec<PostItem>,
}

fn audience(user: Option<&CurrentUser>) -> Audience {
    if user.is_some_and(|user| user.can(Resource::Post, Action::Read)) {
        Audience::Admin
    } else {
        Audience::Public
    }
}

/// Searching reads every post, so visitors may only do it every now and then. Pages show a list together with its facets, so both
/// have a quota of their own.
pub async fn limit_searches(
    user: Option<CurrentUser>,
    State(limits): State<Arc<RateLimits>>,
    ValidQuery(filter): ValidQuery<PostFilter>,
    client: ForwardedFor,
    path: MatchedPath,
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
    let usage = limits
        .blog_search
        .count(&format!("{}:{}", client_key(client.address()), path.as_str()));
    usage.enforce(request, next).await
}

pub async fn list(
    user: Option<CurrentUser>,
    State(blog): State<Blog>,
    ValidQuery(filter): ValidQuery<PostFilter>,
) -> Result<Page<FoundPost>> {
    let (items, total) = blog.posts(&filter, audience(user.as_ref())).await?;
    Ok(Page {
        items,
        page: filter.page,
        limit: filter.limit,
        total,
    })
}

pub async fn facets(
    user: Option<CurrentUser>,
    State(blog): State<Blog>,
    ValidQuery(filter): ValidQuery<PostFilter>,
) -> Result<Success<PostFacets>> {
    Ok(Success(blog.post_facets(&filter, audience(user.as_ref())).await?))
}

pub async fn feed(State(blog): State<Blog>, ValidQuery(query): ValidQuery<FeedQuery>) -> Result<Success<Feed>> {
    let posts = blog.feed(query.limit).await?;
    Ok(Success(Feed { posts }))
}

pub async fn show(
    user: Option<CurrentUser>,
    State(blog): State<Blog>,
    Id(id): Id,
    ValidQuery(query): ValidQuery<DetailQuery>,
) -> Result<Success<PostDetail>> {
    blog.post(id, audience(user.as_ref()), query.track).await.map(Success)
}

pub async fn related(
    user: Option<CurrentUser>,
    State(blog): State<Blog>,
    Id(id): Id,
    ValidQuery(query): ValidQuery<RelatedQuery>,
) -> Result<Success<RelatedPosts>> {
    let posts = blog.related_posts(id, query.limit, audience(user.as_ref())).await?;
    Ok(Success(RelatedPosts { posts }))
}

pub async fn visit(State(blog): State<Blog>, Id(id): Id, client: ForwardedFor) -> Result<StatusCode> {
    blog.visit_post(id, client.address()).await?;
    Ok(StatusCode::NO_CONTENT)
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
    ValidParts(content, based_on): ValidParts<PostContent, BasedOn>,
) -> Result<Success<StoredDraft>> {
    blog.save_draft(id, content, &based_on).await.map(Success)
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
    ValidParts(publication, based_on): ValidParts<Publication, BasedOn>,
) -> Result<Success<WrittenPost>> {
    blog.publish_post(id, publication, &based_on).await.map(Success)
}

pub async fn unpublish(
    _: Permitted<resource::Post, action::Write>,
    State(blog): State<Blog>,
    Id(id): Id,
    ValidParts(content, based_on): ValidParts<EditedContent, BasedOn>,
) -> Result<Success<UnpublishedPost>> {
    blog.unpublish_post(id, content, &based_on).await.map(Success)
}

/// The picture that other sites show next to a link to a post.
pub async fn cover(Id(id): Id, State(blog): State<Blog>) -> Result<impl IntoResponse> {
    let headers = [
        (CONTENT_TYPE, HeaderValue::from_static("image/png")),
        (CACHE_CONTROL, HeaderValue::from_static("public, max-age=3600")),
    ];
    Ok((headers, blog.cover(id).await?))
}
