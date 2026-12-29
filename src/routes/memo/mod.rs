mod asks;
mod databases;
mod documents;
mod files;
mod history;
mod index;
mod live;
mod pages;
mod publications;
mod relations;
mod search;
mod sync;
mod tasks;
#[cfg(test)]
mod tests;
mod views;
mod webhooks;

use std::sync::Arc;

use axum::{
    Router,
    extract::{Request, State},
    http::Method,
    middleware::{Next, from_fn, from_fn_with_state},
    response::Response,
    routing::{delete, get, patch, post, put},
};

use crate::{
    AppState,
    extract::{ForwardedFor, Requester},
    memo::as_program,
    rate_limit::{RateLimiter, RateLimits, client_key},
};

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
        .route("/pages/{id}/blocks/{blockId}/convert", post(documents::convert_block))
        .route(
            "/pages/{id}/markdown",
            put(documents::replace_markdown).patch(documents::change_markdown),
        )
        .route_layer(from_fn_with_state(state.clone(), limit_writing));
    let changing = Router::new()
        .route("/mutations", post(sync::mutate))
        .route("/pages/{id}/duplicate", post(pages::duplicate))
        .route("/public/{slug}/duplicate", post(publications::take))
        .route("/pages/{id}/convert", post(pages::convert))
        .route("/pages/{id}/versions", post(history::add))
        .route("/pages/{id}/versions/{versionId}/restore", post(history::restore))
        .route("/pages/query", post(search::query))
        .route("/quick-notes", post(search::write_quick_note))
        .route("/search", get(search::search))
        .route("/tags/delete", post(search::delete_tags))
        .route("/tags/{id}", patch(search::change_tag))
        .route("/files/prepare", post(files::prepare))
        .route("/webhooks/{id}/test", post(webhooks::test))
        .route("/webhook-deliveries/{id}/redeliver", post(webhooks::send_again))
        .route("/link-preview", get(files::preview_link))
        .route("/passages", post(index::passages))
        .route_layer(from_fn_with_state(state.clone(), limit));
    let asking = Router::new()
        .route("/asks/{id}/messages", get(asks::messages).post(asks::ask))
        .route("/asks/{id}/prompt", post(asks::prompt))
        .route_layer(from_fn_with_state(state.clone(), limit_asking));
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
        .route(
            "/pages/{id}/publication",
            put(publications::publish).delete(publications::unpublish),
        )
        .route("/publications", get(publications::list))
        .route("/publications/slug-check", get(publications::check_slug))
        .route("/asks", get(asks::list).post(asks::add))
        .route("/asks/{id}", patch(asks::change).delete(asks::remove))
        .route("/asks/{id}/answers", post(asks::add_answer))
        .route("/rag/settings", get(index::settings).put(index::choose))
        .route("/rag/model", get(index::models).put(index::choose_model))
        .route("/rag/work", post(index::work))
        .route("/rag/results", put(index::store))
        .route("/embeddings/pending", get(index::pending))
        .route("/embeddings", put(index::store_own))
        .route("/webhooks", get(webhooks::list).post(webhooks::add))
        .route("/webhooks/{id}", patch(webhooks::change).delete(webhooks::remove))
        .route("/webhooks/{id}/secret", post(webhooks::renew_secret))
        .route("/webhooks/{id}/deliveries", get(webhooks::deliveries))
        .merge(databases::router(state))
        .merge(relations::router(state))
        .merge(tasks::router(state))
        .merge(views::router(state))
        .merge(for_visitors(state))
        .merge(asking)
        .merge(writing)
        .merge(changing)
        .layer(from_fn(with_program))
}

/// Pages that are published. Nobody has to sign in for them.
fn for_visitors(state: &AppState) -> Router<AppState> {
    Router::new()
        .route("/public", get(publications::sites))
        .route("/public/{slug}", get(publications::show_site))
        .route("/public/{slug}/pages/{id}", get(publications::show_page))
        .route("/public/{slug}/files/{fileId}", get(publications::show_file))
        .route("/public/{slug}/query/{viewId}", post(publications::find_rows))
        .route_layer(from_fn_with_state(state.clone(), limit_visitors))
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

async fn limit_asking(user: Requester, State(limits): State<Arc<RateLimits>>, request: Request, next: Next) -> Response {
    // Reading a conversation costs nothing.
    if request.method() == Method::GET {
        return next.run(request).await;
    }
    enforce(&limits.memo_asks, user, request, next).await
}

/// The server that draws the pages asks for all of its visitors.
async fn limit_visitors(client: ForwardedFor, State(limits): State<Arc<RateLimits>>, request: Request, next: Next) -> Response {
    let usage = limits.memo_public.count(&client_key(client.address()));
    usage.enforce(request, next).await
}

async fn enforce(limiter: &RateLimiter, user: Requester, mut request: Request, next: Next) -> Response {
    let usage = limiter.count(&user.user.id);
    request.extensions_mut().insert(user);
    usage.enforce(request, next).await
}
