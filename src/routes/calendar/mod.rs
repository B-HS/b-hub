mod admin;
mod events;
mod groups;
mod ics;
mod subscription;

use axum::{
    Router,
    routing::{get, patch, post, put},
};

use crate::AppState;

pub use ics::{ICS, requested_domain};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/events", get(events::month).post(events::create))
        .route("/events/create", post(events::create_from_form))
        .route("/events/range", get(events::range))
        .route("/events/search", get(events::search))
        .route("/events/detail/{uid}", get(events::show))
        .route("/events/{uid}", put(events::replace).patch(events::update).delete(events::remove))
        .route("/groups", get(groups::list).post(groups::create))
        .route("/groups/order", put(groups::reorder))
        .route("/groups/{id}", patch(groups::update).delete(groups::remove))
        .route(
            "/subscription",
            get(subscription::show).post(subscription::create).patch(subscription::update),
        )
        .route("/subscription/regenerate", post(subscription::replace_token))
        .route("/subscription/regenerate-ics", post(subscription::replace_ics_token))
        .route("/{token}", get(ics::feed))
        .nest("/admin", admin::router())
}
