mod categories;
mod tags;

use axum::{Router, routing::get};

use crate::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/categories", get(categories::list).post(categories::create))
        .route("/tags", get(tags::list).post(tags::create))
}
