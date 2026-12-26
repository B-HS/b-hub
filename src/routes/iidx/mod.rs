mod catalog;

use axum::{Router, routing::get};

use crate::{AppState, error::AppError, iidx::answer};

pub fn router(_state: &AppState) -> Router<AppState> {
    Router::new()
        .route("/catalog", get(catalog::list))
        .route("/catalog/state", get(catalog::state))
        .fallback(async || answer(AppError::NotFound))
        .method_not_allowed_fallback(async || answer(AppError::MethodNotAllowed))
}
