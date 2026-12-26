mod account;
mod auth;
mod block;
mod board;
mod catalog;
mod extension;
mod file;
mod import;
mod preference;
mod profile;
mod record;
mod segment;
mod sitemap;
#[cfg(test)]
mod tests;

use axum::{
    Router,
    extract::DefaultBodyLimit,
    routing::{delete, get, post, put},
};

use crate::{
    AppState,
    error::AppError,
    iidx::{MAX_IMPORT_BYTES, MAX_POST_BYTES, MAX_UPLOAD_BYTES, answer},
};

/// As much as the original reads where nothing else is said. Routes that need more have a limit of their own.
const MAX_BODY_BYTES: usize = 4096;

pub fn router(_state: &AppState) -> Router<AppState> {
    Router::new()
        .route("/catalog", get(catalog::list))
        .route("/catalog/state", get(catalog::state))
        .route("/catalog/sync", post(catalog::sync))
        .route("/extension/session", get(extension::session))
        .route("/records", get(record::list).patch(record::save))
        .route("/cache/refresh", post(record::refresh))
        .route(
            "/import/records",
            post(import::records).layer(DefaultBodyLimit::max(MAX_IMPORT_BYTES)),
        )
        .route("/import/status", get(import::status))
        .route("/preferences/display", get(preference::show).patch(preference::save))
        .route("/profiles/me", get(profile::mine).patch(profile::save))
        .route("/profiles/{handle}", get(profile::show))
        .route("/profiles/{handle}/records", get(profile::records))
        .route("/profiles/{handle}/follow", put(profile::follow).delete(profile::unfollow))
        .route("/users", get(profile::list))
        .route("/blocks", get(block::list))
        .route("/blocks/{handle}", put(block::add).delete(block::remove))
        .route("/uploads", post(file::create).layer(DefaultBodyLimit::max(MAX_UPLOAD_BYTES)))
        .route("/files/{*key}", get(file::show))
        .route(
            "/board/posts",
            get(board::list).post(board::publish).layer(DefaultBodyLimit::max(MAX_POST_BYTES)),
        )
        .route(
            "/board/posts/{id}",
            get(board::show)
                .patch(board::edit)
                .delete(board::delete)
                .layer(DefaultBodyLimit::max(MAX_POST_BYTES)),
        )
        .route("/board/posts/{id}/comments", get(board::list_comments).post(board::add_comment))
        .route("/board/comments/{id}", delete(board::delete_comment))
        .route("/board/mine", get(board::mine))
        .route("/sitemap", get(sitemap::show))
        .merge(auth::router())
        .merge(account::router())
        .fallback(async || answer(AppError::NotFound))
        .method_not_allowed_fallback(async || answer(AppError::MethodNotAllowed))
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
}
