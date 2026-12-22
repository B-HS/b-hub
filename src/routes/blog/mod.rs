mod admin;
mod categories;
mod comments;
mod images;
mod messages;
mod posts;
mod site;
mod tags;

use axum::{
    Router,
    middleware::from_fn_with_state,
    routing::{delete, get, patch, post, put},
};

use crate::AppState;

pub fn router(state: AppState) -> Router<AppState> {
    let limited_comments = Router::new()
        .route("/comments", post(comments::create))
        .route("/comments/{id}", patch(comments::update))
        .route_layer(from_fn_with_state(state.clone(), comments::limit_writes));

    Router::new()
        .route(
            "/posts",
            get(posts::list)
                .layer(from_fn_with_state(state, posts::limit_searches))
                .post(posts::create),
        )
        .route("/posts/feed", get(posts::feed))
        .route("/posts/{id}", get(posts::show).put(posts::update))
        .route("/posts/{id}/thumbnail", get(posts::cover))
        .route("/posts/{id}/draft", put(posts::save_draft).delete(posts::discard_draft))
        .route("/posts/{id}/publish", post(posts::publish))
        .route("/posts/{id}/unpublish", post(posts::unpublish))
        .route("/comments", get(comments::list))
        .route("/comments/{id}", delete(comments::remove))
        .merge(limited_comments)
        .route("/categories", get(categories::list).post(categories::create))
        .route("/tags", get(tags::list).post(tags::create))
        .route("/messages", post(messages::create))
        .route("/messages/{id}", delete(messages::remove))
        .route("/messages/user/{id}", get(messages::list))
        .route("/messages/user/{id}/profile", get(messages::profile))
        .route("/tools", get(site::tools))
        .route("/site-links", get(site::links))
        .route("/site-settings", get(site::settings))
        .route("/images", get(images::list))
        .route("/images/prepare", post(images::prepare))
        .route("/images/complete", post(images::complete))
        .route("/images/{id}", delete(images::remove))
        .nest("/admin", admin::router())
}
