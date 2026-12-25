mod comments;
mod follows;
mod images;
mod messages;
mod posts;
mod site;
mod taxonomy;
mod users;

use axum::Router;
use garde::Validate;
use serde::Deserialize;

use crate::AppState;

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
struct Visibility {
    is_hide: bool,
}

pub fn router() -> Router<AppState> {
    Router::new()
        .merge(comments::router())
        .merge(follows::router())
        .merge(images::router())
        .merge(messages::router())
        .merge(posts::router())
        .merge(site::router())
        .merge(taxonomy::router())
        .merge(users::router())
}
