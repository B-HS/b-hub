mod pages;
mod sync;
#[cfg(test)]
mod tests;

use std::sync::Arc;

use axum::{
    Router,
    extract::{Request, State},
    middleware::{Next, from_fn_with_state},
    response::Response,
    routing::{get, post},
};

use crate::{AppState, extract::Requester, rate_limit::RateLimits};

pub fn router(state: &AppState) -> Router<AppState> {
    let changing = Router::new()
        .route("/mutations", post(sync::mutate))
        .route_layer(from_fn_with_state(state.clone(), limit));
    Router::new()
        .route("/bootstrap", get(sync::bootstrap))
        .route("/changes", get(sync::changes))
        .route("/pages", get(pages::list).post(pages::create))
        .route("/pages/{id}", get(pages::show).patch(pages::update))
        .route("/pages/{id}/move", post(pages::relocate))
        .route("/pages/{id}/trash", post(pages::trash))
        .route("/pages/{id}/restore", post(pages::restore))
        .merge(changing)
}

/// Clients that keep sending changes would keep the space locked for the other devices of the user.
async fn limit(user: Requester, State(limits): State<Arc<RateLimits>>, mut request: Request, next: Next) -> Response {
    let usage = limits.memo_changes.count(&user.user.id);
    request.extensions_mut().insert(user);
    usage.enforce(request, next).await
}
