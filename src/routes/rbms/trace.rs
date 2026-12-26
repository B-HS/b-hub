//! Traces of plays and the notes of charts. Bundle S9 writes this.

use axum::Router;

use crate::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
}
