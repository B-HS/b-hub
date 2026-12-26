mod admin;
mod categories;
mod comments;
pub mod images;
mod lifecycle;
mod messages;
mod posts;
mod site;
mod tags;

use axum::Router;

use crate::AppState;

pub use lifecycle::JOBS;

pub fn router(state: AppState) -> Router<AppState> {
    Router::new()
        .merge(categories::router())
        .merge(comments::router(state.clone()))
        .merge(images::router())
        .merge(messages::router())
        .merge(posts::router(state))
        .merge(site::router())
        .merge(tags::router())
        .nest("/admin", admin::router())
        .nest("/lifecycle", lifecycle::router())
}
