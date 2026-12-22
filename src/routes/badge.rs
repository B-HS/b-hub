use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Request, State},
    http::{
        HeaderName, HeaderValue,
        header::{CACHE_CONTROL, CONTENT_TYPE},
    },
    middleware::{Next, from_fn_with_state},
    response::{IntoResponse, Response},
    routing::get,
};

use crate::{
    AppState,
    badge::{AVAILABLE_FONTS, AvailableFonts, BadgeDescription, Badges},
    error::Result,
    extract::{ForwardedFor, ValidQuery},
    rate_limit::RateLimits,
};

const LIMITED_PATH: &str = "badge:image";
/// The address describes the whole badge, so what it shows never changes.
const FOREVER: HeaderValue = HeaderValue::from_static("public, max-age=31536000, immutable");
const PNG: HeaderValue = HeaderValue::from_static("image/png");
const CDN_CACHE_CONTROL: HeaderName = HeaderName::from_static("cdn-cache-control");
const X_CACHE: HeaderName = HeaderName::from_static("x-cache");

pub fn router(state: &AppState) -> Router<AppState> {
    let limited = Router::new()
        .route("/image", get(image))
        .route_layer(from_fn_with_state(state.clone(), limit));
    Router::new().route("/fonts", get(fonts)).merge(limited)
}

async fn limit(client: ForwardedFor, State(limits): State<Arc<RateLimits>>, request: Request, next: Next) -> Response {
    let usage = limits.public.count(&format!("{}:{LIMITED_PATH}", client.address()));
    usage.enforce(request, next).await
}

async fn image(State(badges): State<Badges>, ValidQuery(description): ValidQuery<BadgeDescription>) -> Result<impl IntoResponse> {
    let badge = badges.badge(description).await?;
    let headers = [
        (CONTENT_TYPE, PNG),
        (X_CACHE, HeaderValue::from_static(if badge.is_cached { "HIT" } else { "MISS" })),
        (CACHE_CONTROL, FOREVER),
        (CDN_CACHE_CONTROL, FOREVER),
    ];
    Ok((headers, badge.picture))
}

async fn fonts() -> Json<AvailableFonts> {
    Json(AVAILABLE_FONTS)
}
