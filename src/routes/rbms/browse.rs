//! What everybody may read on the pages. Bundle S10 writes this.

use axum::Router;

use crate::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
}
