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
mod iidx;
pub mod jobs;
mod lazy;
mod logs;
mod luck;
mod mail;
mod me;
mod memo;
mod metrics;
mod rbms;
mod resume;
mod site_auth;
mod spotify;
mod trender;
mod trip;
mod uploads;
mod weather;
mod website;

use axum::{
    Router,
    extract::DefaultBodyLimit,
    http::{HeaderValue, header::CACHE_CONTROL},
    middleware::{from_fn, from_fn_with_state},
    response::{IntoResponse, Response},
    routing::{delete, get},
};
use tower_http::{
    compression::{
        CompressionLayer,
        predicate::{DefaultPredicate, NotForContentType, Predicate},
    },
    set_header::SetResponseHeaderLayer,
};

use crate::{
    AppState, auth,
    domain::Domain,
    error::AppError,
    middleware::{
        App, admit_programs, catch_panics, cors, hold_body, isolate, log_capture, origin_guard, private_cache, request_log,
        security_headers,
    },
};

use caldav::discovery as caldav_discovery;

const MAX_BODY_BYTES: usize = 5 * 1024 * 1024;
/// Compressing these again gains nothing, and takes away the length that whoever downloads them shows.
const COMPRESSED_ALREADY: NotForContentType = NotForContentType::const_new("application/zip");
const REVALIDATE: HeaderValue = HeaderValue::from_static("public, max-age=0, must-revalidate");

/// Whether an application can be switched on.
pub const fn is_complete(app: Domain) -> bool {
    match app {
        Domain::Luck => luck::IS_COMPLETE,
        Domain::Lazy => lazy::IS_COMPLETE,
        Domain::Iidx => iidx::IS_COMPLETE,
        Domain::Trip => trip::IS_COMPLETE,
        Domain::Rbms => rbms::IS_COMPLETE,
        _ => true,
    }
}

pub fn router(state: AppState) -> Router {
    let guarded = Router::new()
        .route("/health", get(health::check))
        .route("/health/ready", get(health::readiness))
        .route(
            "/auth/token",
            get(api_tokens::list).post(api_tokens::create).delete(api_tokens::revoke),
        )
        .route("/auth/token/permissions", get(api_tokens::permissions))
        .route("/auth/token/{id}", delete(api_tokens::delete))
        .nest("/admin", admin::router())
        .nest("/ai", ai::router(&state))
        .merge(badge::router(&state))
        .nest("/blog", blog::router(state.clone()))
        .nest("/calendar", calendar::router())
        .nest("/drive", drive::router())
        .nest("/jobs", jobs::router())
        .nest("/logs", logs::router())
        .nest("/mail", mail::router(&state))
        .nest("/me", me::router())
        .nest("/memo", memo::router(&state))
        .nest("/metrics", metrics::router())
        .nest("/resume", resume::router())
        .nest("/spotify", spotify::router(state.clone()))
        .nest("/trender", trender::router(state.clone()))
        .nest("/weather", weather::router(state.clone()))
        .layer(from_fn_with_state(state.clone(), admit_programs))
        .layer(from_fn_with_state(state.auth.clone(), origin_guard));
    let bodies = from_fn_with_state(state.bodies.clone(), hold_body);
    // The endpoints of better-auth check where requests come from themselves, and refuse them in their own words.
    let hub = Router::new()
        .nest("/auth", auth::router(state.auth.clone()))
        .merge(guarded)
        .fallback(async || AppError::NotFound)
        .method_not_allowed_fallback(async || AppError::MethodNotAllowed)
        .layer(bodies.clone())
        .layer(from_fn(catch_panics))
        .layer(from_fn_with_state(state.auth.clone(), private_cache))
        .layer(from_fn_with_state(state.clone(), request_log))
        .layer(cors(state.console.clone()));

    let app = |domain, answer: fn(AppError) -> Response| App {
        domain,
        switches: state.switches.clone(),
        answer,
    };
    let luck_app = app(Domain::Luck, AppError::into_response);
    let lazy_app = app(Domain::Lazy, crate::lazy::answer);
    let iidx_app = app(Domain::Iidx, crate::iidx::answer);
    let trip_app = app(Domain::Trip, crate::trip::answer);
    let rbms_app = app(Domain::Rbms, crate::rbms::answer);
    // Applications have sites, users and rules of their own. Those of the hub about origins and caches do not hold for them.
    // The one of the game makes room for its large bodies itself, and luck takes none.
    let apps = Router::new()
        .nest("/luck", luck::router(&state).layer(from_fn_with_state(luck_app, isolate)))
        .nest(
            "/lazy",
            lazy::router(&state)
                .layer(bodies.clone())
                .layer(from_fn_with_state(lazy_app, isolate)),
        )
        .nest(
            "/iidx",
            iidx::router(&state)
                .layer(bodies.clone())
                .layer(from_fn_with_state(iidx_app, isolate)),
        )
        .nest(
            "/trip",
            trip::router(&state)
                .layer(bodies.clone())
                .layer(from_fn_with_state(trip_app, isolate)),
        )
        .nest("/rbms", rbms::router(&state).layer(from_fn_with_state(rbms_app, isolate)))
        .layer(from_fn_with_state(state.clone(), request_log));
    let api = Router::new().merge(hub).merge(apps);
    // These have places of their own for their bodies, on the disk.
    let files = Router::new()
        .merge(uploads::router())
        .layer(from_fn_with_state(state.auth.clone(), origin_guard))
        .layer(from_fn(catch_panics))
        .layer(from_fn_with_state(state.auth.clone(), private_cache))
        .layer(from_fn_with_state(state.clone(), request_log))
        .layer(cors(state.console.clone()));

    Router::new()
        .nest("/api", api)
        .merge(files)
        .merge(caldav::router().layer(bodies.clone()))
        .merge(website::router().layer(bodies))
        .layer(from_fn(catch_panics))
        .fallback(async || AppError::NotFound)
        .layer(from_fn_with_state(state.clone(), log_capture))
        .layer(from_fn(security_headers))
        .layer(SetResponseHeaderLayer::if_not_present(CACHE_CONTROL, REVALIDATE))
        .layer(CompressionLayer::new().compress_when(DefaultPredicate::new().and(COMPRESSED_ALREADY)))
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .with_state(state)
}
