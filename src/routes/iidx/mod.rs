use axum::Router;

use crate::{AppState, error::AppError, iidx::answer};

pub fn router(_state: &AppState) -> Router<AppState> {
    Router::new()
        .fallback(async || answer(AppError::NotFound))
        .method_not_allowed_fallback(async || answer(AppError::MethodNotAllowed))
}
