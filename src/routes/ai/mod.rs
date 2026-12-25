mod admin;
mod attachments;
mod chat;
mod connections;
mod prompts;
mod sessions;

use std::sync::Arc;

use axum::{
    Router,
    extract::{DefaultBodyLimit, Request, State},
    middleware::{Next, from_fn_with_state},
    response::Response,
    routing::{delete, get, patch, post},
};
use serde::Serialize;

use crate::{AppState, extract::CurrentUser, rate_limit::RateLimits};

const MAX_UPLOAD_BYTES: usize = 21 * 1024 * 1024;

#[derive(Serialize)]
pub struct Deleted {
    deleted: bool,
}

const DELETED: Deleted = Deleted { deleted: true };

pub fn router(state: &AppState) -> Router<AppState> {
    let limited = |kind: &'static str| {
        from_fn_with_state(
            state.clone(),
            move |user: CurrentUser, limits: State<Arc<RateLimits>>, request: Request, next: Next| limit(kind, user, limits, request, next),
        )
    };
    let messages = Router::new()
        .route("/sessions/{id}/messages", post(chat::send))
        .route("/sessions/{id}/messages/stream", post(chat::stream))
        .route_layer(limited("ai:chat:send"));
    let completions = Router::new()
        .route("/completions", post(chat::complete))
        .route("/completions/stream", post(chat::stream_completion))
        .route_layer(limited("ai:chat:completion"));
    let uploads = Router::new()
        .route("/attachments", post(attachments::upload))
        .layer(DefaultBodyLimit::max(MAX_UPLOAD_BYTES))
        .route_layer(limited("ai:attachment:upload"));

    Router::new()
        .route(
            "/providers",
            post(connections::create)
                .route_layer(limited("ai:provider:connect"))
                .get(connections::list),
        )
        .route("/providers/{id}", patch(connections::update).delete(connections::remove))
        .route("/prompts", get(prompts::list).post(prompts::create))
        .route("/prompts/{id}", patch(prompts::update).delete(prompts::remove))
        .route("/sessions", get(sessions::list).post(sessions::create))
        .route("/sessions/{id}", patch(sessions::update).delete(sessions::remove))
        .route("/sessions/{id}/messages", get(sessions::messages))
        .route("/attachments/{id}", delete(attachments::remove))
        .route("/{provider}/models", get(connections::models))
        .route(
            "/{provider}/models/refresh",
            post(connections::refresh_models).route_layer(limited("ai:model:refresh")),
        )
        .merge(messages)
        .merge(completions)
        .merge(uploads)
        .nest("/admin", admin::router())
}

/// Models cost money and their providers refuse whoever asks too often, so users may only do it every now and then.
async fn limit(kind: &'static str, user: CurrentUser, State(limits): State<Arc<RateLimits>>, mut request: Request, next: Next) -> Response {
    let usage = limits.ai.count(&format!("{}:{kind}", user.0.id));
    request.extensions_mut().insert(user);
    usage.enforce(request, next).await
}
