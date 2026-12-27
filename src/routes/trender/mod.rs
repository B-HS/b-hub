mod articles;
mod ingest;
mod marks;
mod reports;
mod sources;

use axum::{
    Router,
    http::{HeaderValue, header::CACHE_CONTROL},
    middleware::from_fn_with_state,
    routing::{get, post, put},
};
use chrono::TimeDelta;
use futures_util::FutureExt;
use tower_http::set_header::SetResponseHeaderLayer;

use crate::{
    AppState,
    domain::Domain,
    jobs::{Job, to_result},
};

const PRIVATE: HeaderValue = HeaderValue::from_static("private, no-store");

/// Work that is started at certain times.
pub const JOBS: [Job; 1] = [Job {
    domain: Domain::Trender,
    name: "collect",
    // It runs every hour. Once it may fail.
    overdue_after: Some(TimeDelta::hours(3)),
    run: |state| async move { to_result(state.trender.collect().await?) }.boxed(),
    preview: |state| async move { to_result(state.trender.preview_collection().await?) }.boxed(),
}];

pub fn router(state: AppState) -> Router<AppState> {
    let private = Router::new()
        .route("/marks", get(marks::show))
        .route("/bookmarks", get(marks::bookmarks))
        .route(
            "/articles/{id}/bookmark",
            put(marks::bookmark_article).delete(marks::remove_article_bookmark),
        )
        .route("/articles/{id}/view", put(marks::view_article))
        .route(
            "/reports/{id}/bookmark",
            put(marks::bookmark_report).delete(marks::remove_report_bookmark),
        )
        .route("/sources/status", get(sources::status))
        .route_layer(SetResponseHeaderLayer::overriding(CACHE_CONTROL, PRIVATE));

    Router::new()
        .route(
            "/articles",
            get(articles::list).layer(from_fn_with_state(state, articles::limit_searches)),
        )
        .route("/articles/{id}", get(articles::show))
        .route("/sources", get(sources::list))
        .route("/summary", get(articles::summary))
        .route("/reports", get(reports::list))
        .route("/reports/{id}", get(reports::show))
        .route("/ingest", post(ingest::receive))
        .route("/ingest/check", post(ingest::check))
        .merge(private)
}
