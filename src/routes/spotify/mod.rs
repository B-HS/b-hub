mod accounts;
mod admin;
mod data;
mod keys;
mod playing;
mod widget_tokens;

use axum::{
    Router,
    middleware::from_fn_with_state,
    routing::{delete, get, patch},
};

use crate::AppState;

pub fn router(state: AppState) -> Router<AppState> {
    let widgets = Router::new()
        .route("/playing/{token}", get(playing::image))
        .route("/playing/{token}/widget", get(playing::page))
        .route("/playing/{token}/data", get(playing::data))
        .route_layer(from_fn_with_state(state, playing::limit));

    Router::new()
        .route("/accounts", get(accounts::list))
        .route("/accounts/connect", get(accounts::connect))
        .route("/accounts/connect/callback", get(accounts::finish_connecting))
        .route(
            "/accounts/{id}",
            get(accounts::show).patch(accounts::update).delete(accounts::remove),
        )
        .route("/keys", get(keys::list).post(keys::create))
        .route("/keys/{id}", delete(keys::remove))
        .route("/widget-tokens", get(widget_tokens::list).post(widget_tokens::create))
        .route("/widget-tokens/{id}", delete(widget_tokens::remove))
        .route("/widget-tokens/{id}/active", patch(widget_tokens::activate))
        .route("/now-playing", get(data::now_playing))
        .route("/playlists", get(data::playlists))
        .merge(widgets)
        .nest("/admin", admin::router())
}
