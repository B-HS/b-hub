mod api_limits;
mod api_tokens;
mod dashboard;
mod requests;
mod sessions;
mod users;

use axum::Router;

use crate::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .merge(api_limits::router())
        .merge(api_tokens::router())
        .merge(dashboard::router())
        .merge(requests::router())
        .merge(sessions::router())
        .merge(users::router())
}
