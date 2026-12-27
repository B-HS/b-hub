mod admin;
mod assets;
mod folders;
mod items;
mod lifecycle;
mod uploads;

use axum::{
    Router,
    routing::{get, post},
};

use crate::AppState;

pub use lifecycle::JOBS;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/assets", get(assets::list).post(uploads::upload))
        .route("/assets/prepare", post(uploads::prepare))
        .route("/assets/{id}", get(assets::show).patch(assets::update).delete(assets::remove))
        .route("/assets/{id}/download", get(assets::download))
        .route("/assets/{id}/download-url", get(assets::download_url))
        .route("/quota", get(assets::quota))
        .route("/usage", get(assets::usage))
        .route("/folders", get(folders::list).post(folders::create))
        .route("/folders/{id}", get(folders::show).patch(folders::update).delete(folders::remove))
        .nest("/admin", admin::router())
        .nest("/items", items::router())
}
