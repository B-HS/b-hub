mod accounts;
mod admin;
mod drafts;
mod messages;
mod sync;
mod uploads;

use std::sync::Arc;

use axum::{
    Router,
    extract::{DefaultBodyLimit, Request, State},
    middleware::{Next, from_fn_with_state},
    response::Response,
    routing::{delete, get, patch, post, put},
};
use serde::Serialize;

use crate::{
    AppState,
    extract::CurrentUser,
    mail::{MAX_FILE_BYTES, Outcome},
    rate_limit::{RateLimiter, RateLimits, Usage},
};

/// Leaves room for the parts of a form that are not the file.
const MAX_UPLOAD_BYTES: usize = MAX_FILE_BYTES + 1024 * 1024;
/// Messages may contain a megabyte of characters twice.
const MAX_MESSAGE_BYTES: usize = 10 * 1024 * 1024;

#[derive(Serialize)]
pub struct Updated {
    updated: bool,
}

#[derive(Serialize)]
pub struct Deleted {
    deleted: bool,
}

const UPDATED: Updated = Updated { updated: true };
const DELETED: Deleted = Deleted { deleted: true };

/// Adds to an answer what became of every message.
#[derive(Serialize)]
pub struct Reported<T> {
    #[serde(flatten)]
    answer: T,
    #[serde(flatten)]
    outcome: Outcome,
}

pub fn router(state: &AppState) -> Router<AppState> {
    let limited_by = |limiter: fn(&RateLimits) -> &RateLimiter, kind: &'static str| {
        from_fn_with_state(
            state.clone(),
            move |user: CurrentUser, State(limits): State<Arc<RateLimits>>, request: Request, next: Next| {
                let usage = limiter(&limits).count(&format!("{}:{kind}", user.0.id));
                limit(usage, user, request, next)
            },
        )
    };
    let limited = |kind| limited_by(|limits| &limits.mail, kind);
    let sending = Router::new()
        .route("/messages/send", post(messages::send))
        .route("/messages/{id}/reply", post(messages::reply))
        .route("/messages/{id}/forward", post(messages::forward))
        .route_layer(limited("mail:messages:send"));
    let synchronizing = Router::new()
        .route("/sync", post(sync::synchronize))
        .route_layer(limited("mail:sync"));
    let synchronizing_history = Router::new()
        .route("/sync/historical", post(sync::synchronize_history))
        .route_layer(limited_by(|limits| &limits.mail_history, "mail:sync:historical"));
    let synchronizing_for_others = Router::new()
        .route("/admin/accounts/{id}/sync", post(admin::synchronize))
        .route_layer(limited("mail:admin:sync"));
    let testing = Router::new()
        .route("/accounts/test", post(accounts::test_new))
        .route("/accounts/{id}/test", post(accounts::test))
        .route_layer(limited("mail:accounts:test"));
    let connecting = Router::new()
        .route("/accounts/{id}/connection", patch(accounts::change_connection))
        .route_layer(limited("mail:accounts:connection"));
    let uploads = Router::new()
        .route("/uploads", post(uploads::upload))
        .layer(DefaultBodyLimit::max(MAX_UPLOAD_BYTES));

    Router::new()
        .route("/accounts", get(accounts::list).post(accounts::create))
        .route("/accounts/order", put(accounts::reorder))
        .route("/accounts/connect/google", get(accounts::connect))
        .route("/accounts/connect/google/callback", get(accounts::finish_connecting))
        .route(
            "/accounts/{id}",
            get(accounts::show).patch(accounts::update).delete(accounts::remove),
        )
        .route("/providers", get(accounts::providers))
        .route("/folders", get(messages::folders))
        .route("/messages", get(messages::list))
        .route("/messages/search", get(messages::search))
        .route("/messages/thread", get(messages::thread))
        .route("/messages/senders", get(messages::senders))
        .route("/messages/mark-read", post(messages::mark_read))
        .route("/messages/mark-all-read", post(messages::mark_all_read))
        .route("/messages/mark-unread", post(messages::mark_unread))
        .route("/messages/star", post(messages::star))
        .route("/messages/unstar", post(messages::unstar))
        .route("/messages/move", post(messages::move_to_folder))
        .route("/messages/delete", post(messages::remove))
        .route("/messages/{id}", get(messages::show))
        .route("/messages/{id}/attachments/{attachment_id}", get(messages::download))
        .route("/drafts", post(drafts::create))
        .route("/drafts/{id}", put(drafts::update).delete(drafts::remove))
        .route("/sync/status", get(sync::status))
        .route("/sync/logs", get(sync::logs))
        .route("/uploads", get(uploads::list))
        .route("/uploads/{id}", delete(uploads::remove))
        .merge(sending)
        .merge(synchronizing)
        .merge(synchronizing_history)
        .merge(synchronizing_for_others)
        .merge(testing)
        .merge(connecting)
        .nest("/admin", admin::router())
        .layer(DefaultBodyLimit::max(MAX_MESSAGE_BYTES))
        .merge(uploads)
}

/// Mail servers block those who ask too often, so users may only do so now and then.
async fn limit(usage: Usage, user: CurrentUser, mut request: Request, next: Next) -> Response {
    request.extensions_mut().insert(user);
    usage.enforce(request, next).await
}
