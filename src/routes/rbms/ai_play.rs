//! What the AI makes of single plays. Bundle S11b writes this.

use axum::Router;

use crate::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
}
