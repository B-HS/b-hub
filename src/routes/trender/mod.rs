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
use tower_http::set_header::SetResponseHeaderLayer;

use crate::AppState;

const PRIVATE: HeaderValue = HeaderValue::from_static("private, no-store");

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
