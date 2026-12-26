use axum::Router;

use crate::{AppState, error::AppError, jobs::Job, trip::answer};

/// Whether every address is there. Until then the application cannot be switched on, because clients take a missing one for an answer.
pub const IS_COMPLETE: bool = false;

/// Work that is started at certain times.
pub const JOBS: [Job; 0] = [];

pub fn router(_state: &AppState) -> Router<AppState> {
    Router::new()
        .fallback(async || answer(AppError::NotFound))
        .method_not_allowed_fallback(async || answer(AppError::MethodNotAllowed))
}
