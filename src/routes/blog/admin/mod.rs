mod comments;
mod images;
mod messages;
mod posts;
mod site;
mod taxonomy;

use axum::Router;

use crate::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .merge(comments::router())
        .merge(images::router())
        .merge(messages::router())
        .merge(posts::router())
        .merge(site::router())
        .merge(taxonomy::router())
}
