mod admin;
mod ai;
mod api_tokens;
mod badge;
mod blog;
mod caldav;
mod calendar;
mod connection;
mod drive;
mod health;
mod logs;
mod mail;
mod me;
mod metrics;
mod resume;
mod spotify;
mod trender;
mod weather;

use axum::{
    Router,
    extract::DefaultBodyLimit,
    http::{HeaderValue, header::CACHE_CONTROL},
    middleware::{from_fn, from_fn_with_state},
    routing::{delete, get},
};
use tower_http::{compression::CompressionLayer, set_header::SetResponseHeaderLayer};

use crate::{
    AppState, auth,
    error::AppError,
    middleware::{cors, log_capture, origin_guard, private_cache, request_log, security_headers},
    pages,
};

pub use caldav::discovery as caldav_discovery;

const MAX_BODY_BYTES: usize = 5 * 1024 * 1024;
const REVALIDATE: HeaderValue = HeaderValue::from_static("public, max-age=0, must-revalidate");

pub fn router(state: AppState) -> Router {
    let guarded = Router::new()
        .route("/health", get(health::check))
        .route(
            "/auth/token",
            get(api_tokens::list).post(api_tokens::create).delete(api_tokens::revoke),
        )
        .route("/auth/token/{id}", delete(api_tokens::delete))
        .nest("/admin", admin::router())
        .nest("/ai", ai::router(&state))
        .nest("/badge", badge::router(&state))
        .nest("/blog", blog::router(state.clone()))
        .nest("/calendar", calendar::router())
        .nest("/drive", drive::router())
        .nest("/logs", logs::router())
        .nest("/mail", mail::router(&state))
        .nest("/me", me::router())
        .nest("/metrics", metrics::router())
        .nest("/resume", resume::router())
        .nest("/spotify", spotify::router(state.clone()))
        .nest("/trender", trender::router(state.clone()))
        .nest("/weather", weather::router(state.clone()))
        .layer(from_fn_with_state(state.auth.clone(), origin_guard));
    // The endpoints of better-auth check where requests come from themselves, and refuse them in their own words.
    let api = Router::new()
        .nest("/auth", auth::router(state.auth.clone()))
        .merge(guarded)
        .fallback(async || AppError::NotFound)
        .method_not_allowed_fallback(async || AppError::MethodNotAllowed)
        .layer(from_fn_with_state(state.auth.clone(), private_cache))
        .layer(from_fn_with_state(state.clone(), request_log))
        .layer(cors(state.console.clone()));

    Router::new()
        .nest("/api", api)
        .merge(caldav::router())
        .merge(pages::router())
        .fallback(async || AppError::NotFound)
        .layer(from_fn_with_state(state.clone(), log_capture))
        .layer(from_fn(security_headers))
        .layer(SetResponseHeaderLayer::if_not_present(CACHE_CONTROL, REVALIDATE))
        .layer(CompressionLayer::new())
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .with_state(state)
}
