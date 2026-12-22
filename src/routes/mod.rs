mod blog;
mod health;

use axum::{
    Router,
    http::{HeaderValue, header::CACHE_CONTROL},
    middleware::{from_fn, from_fn_with_state},
    routing::get,
};
use tower_http::{compression::CompressionLayer, set_header::SetResponseHeaderLayer};

use crate::{
    AppState,
    error::AppError,
    middleware::{cors, log_capture, security_headers},
};

const REVALIDATE: HeaderValue = HeaderValue::from_static("public, max-age=0, must-revalidate");

pub fn router(state: AppState) -> Router {
    let api = Router::new()
        .route("/health", get(health::check))
        .nest("/blog", blog::router())
        .fallback(async || AppError::NotFound)
        .method_not_allowed_fallback(async || AppError::MethodNotAllowed)
        .layer(cors());

    Router::new()
        .nest("/api", api)
        .fallback(async || AppError::NotFound)
        .layer(from_fn_with_state(state.clone(), log_capture))
        .layer(from_fn(security_headers))
        .layer(SetResponseHeaderLayer::if_not_present(CACHE_CONTROL, REVALIDATE))
        .layer(CompressionLayer::new())
        .with_state(state)
}
