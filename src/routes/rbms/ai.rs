//! Keys, models, limits and usage of the AI services. Bundle S7 writes this.

use axum::Router;

use crate::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
}
