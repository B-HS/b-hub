//! Scores, replays, rankings, rivals, settings, builds and excluded charts. Bundle S2 writes this.

use axum::Router;

use crate::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
}
