mod documents;
mod files;
mod history;
mod live;
mod pages;
mod search;
mod sync;
#[cfg(test)]
mod tests;

use std::sync::Arc;

use axum::{
    Router,
    extract::{Request, State},
    middleware::{Next, from_fn, from_fn_with_state},
    response::Response,
    routing::{delete, get, patch, post, put},
};

use chrono::TimeDelta;
use futures_util::FutureExt;

use crate::{
    AppState,
    domain::Domain,
    extract::Requester,
    jobs::{DAILY, Job, to_result},
    memo::as_program,
    rate_limit::{RateLimiter, RateLimits},
};

/// Work that is started at certain times.
pub const JOBS: [Job; 2] = [
    Job {
        domain: Domain::Memo,
        name: "settle",
        overdue_after: Some(TimeDelta::hours(1)),
        run: |state| async move { to_result(state.memo.settle().await?) }.boxed(),
        preview: |state| async move { to_result(state.memo.preview_settling().await?) }.boxed(),
    },
    Job {
        domain: Domain::Memo,
        name: "purge",
        overdue_after: DAILY,
        run: |state| async move { to_result(state.memo.purge().await?) }.boxed(),
        preview: |state| async move { to_result(state.memo.preview_purge().await?) }.boxed(),
    },
];

pub fn router(state: &AppState) -> Router<AppState> {
    let writing = Router::new()
        .route("/presence", post(live::show_presence))
        .route("/pages/{id}/document/updates", post(documents::add_update))
        .route("/pages/{id}/blocks", post(documents::insert_blocks))
        .route("/pages/{id}/blocks/move", post(documents::move_blocks))
        .route(
            "/pages/{id}/blocks/{blockId}",
            patch(documents::change_block).delete(documents::delete_block),
        )
        .route(
            "/pages/{id}/markdown",
            put(documents::replace_markdown).patch(documents::change_markdown),
        )
        .route_layer(from_fn_with_state(state.clone(), limit_writing));
    let changing = Router::new()
        .route("/mutations", post(sync::mutate))
        .route("/pages/{id}/duplicate", post(pages::duplicate))
        .route("/pages/{id}/convert", post(pages::convert))
        .route("/pages/{id}/versions", post(history::add))
        .route("/pages/{id}/versions/{versionId}/restore", post(history::restore))
        .route("/pages/query", post(search::query))
        .route("/quick-notes", post(search::write_quick_note))
        .route("/search", get(search::search))
        .route("/tags/delete", post(search::delete_tags))
        .route("/tags/{id}", patch(search::change_tag))
        .route("/files/prepare", post(files::prepare))
        .route("/link-preview", get(files::preview_link))
        .route_layer(from_fn_with_state(state.clone(), limit));
    Router::new()
        .route("/bootstrap", get(sync::bootstrap))
        .route("/changes", get(sync::changes))
        .route("/events", get(live::events))
        .route("/files", get(files::list))
        .route("/files/{id}", get(files::show).patch(files::update).delete(files::remove))
        .route("/pages", get(pages::list).post(pages::create))
        .route("/pages/{id}", get(pages::show).patch(pages::update).delete(pages::purge))
        .route("/trash", delete(pages::empty_trash))
        .route("/pages/{id}/move", post(pages::relocate))
        .route("/pages/{id}/archive", post(pages::archive))
        .route("/pages/{id}/unarchive", post(pages::unarchive))
        .route("/pages/{id}/history", get(history::list))
        .route("/pages/{id}/versions", get(history::versions))
        .route(
            "/pages/{id}/versions/{versionId}",
            get(history::show).patch(history::rename).delete(history::remove),
        )
        .route("/pages/{id}/versions/{versionId}/markdown", get(history::markdown))
        .route("/pages/{id}/trash", post(pages::trash))
        .route("/pages/{id}/restore", post(pages::restore))
        .route("/pages/{id}/state", put(pages::note_visit))
        .route("/quick-notes/lookup", get(search::quick_notes))
        .route("/settings", get(search::settings).patch(search::change_settings))
        .route("/tags", get(search::tags))
        .route("/pages/{id}/document", get(documents::show))
        .route("/pages/{id}/blocks", get(documents::blocks))
        .route("/pages/{id}/markdown", get(documents::markdown))
        .route("/pages/{id}/backlinks", get(documents::backlinks))
        .merge(writing)
        .merge(changing)
        .layer(from_fn(with_program))
}

/// Notes the name of the token, for the history of what a program changes.
async fn with_program(request: Request, next: Next) -> Response {
    let program = request
        .extensions()
        .get::<Requester>()
        .and_then(Requester::program)
        .map(str::to_owned);
    as_program(program.as_deref(), next.run(request)).await
}

/// Clients that keep sending changes would keep the space locked for the other devices of the user.
async fn limit(user: Requester, State(limits): State<Arc<RateLimits>>, request: Request, next: Next) -> Response {
    enforce(&limits.memo_changes, user, request, next).await
}

/// Editors send what was written every second.
async fn limit_writing(user: Requester, State(limits): State<Arc<RateLimits>>, request: Request, next: Next) -> Response {
    enforce(&limits.memo_updates, user, request, next).await
}

async fn enforce(limiter: &RateLimiter, user: Requester, mut request: Request, next: Next) -> Response {
    let usage = limiter.count(&user.user.id);
    request.extensions_mut().insert(user);
    usage.enforce(request, next).await
}
