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
        .route("/assets/{id}/status", post(uploads::start))
        .route("/assets/{id}/gdrive-token", post(uploads::google_drive_token))
        .route("/assets/{id}/complete", post(uploads::complete))
        .route("/quota", get(assets::quota))
        .route("/usage", get(assets::usage))
        .route("/folders", get(folders::list).post(folders::create))
        .route("/folders/{id}", get(folders::show).patch(folders::update).delete(folders::remove))
        .route("/lifecycle/evict-r2", get(lifecycle::evict).post(lifecycle::evict))
        .route("/lifecycle/evict-local", get(lifecycle::evict_local).post(lifecycle::evict_local))
        .route("/lifecycle/auto-promote", get(lifecycle::promote).post(lifecycle::promote))
        .route("/lifecycle/clean-uploads", get(lifecycle::clean).post(lifecycle::clean))
        .nest("/admin", admin::router())
        .nest("/items", items::router())
}
