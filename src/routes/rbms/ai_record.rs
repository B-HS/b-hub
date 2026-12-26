//! What the AI makes of all results of a player. Bundle S11a writes this.

use axum::Router;

use crate::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
}
