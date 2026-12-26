//! Difficulty tables, also in the form that other games read. Bundle S3 writes this.

use axum::Router;

use crate::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
}
