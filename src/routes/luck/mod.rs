use axum::Router;

use crate::{AppState, error::AppError};

pub fn router(_state: &AppState) -> Router<AppState> {
    Router::new()
        .fallback(async || AppError::NotFound)
        .method_not_allowed_fallback(async || AppError::MethodNotAllowed)
}
