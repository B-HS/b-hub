mod account;
mod ai;
mod ai_play;
mod ai_record;
mod browse;
mod course;
mod dashboard;
mod folder;
mod link;
mod play;
mod system;
mod table;
mod trace;
mod training;

use axum::{
    Router,
    extract::{Request, State},
    middleware::{Next, from_fn_with_state},
    response::Response,
};

use futures_util::FutureExt;
use serde_json::{Value, json};

use crate::{
    AppState,
    domain::Domain,
    error::AppError,
    jobs::{DAILY, Job, to_result},
    rbms::{RefreshOptions, Result, address, answer, check_origin},
};

/// Whether every address is there. Until then the application cannot be switched on, because clients take a missing one for an answer.
pub const IS_COMPLETE: bool = false;

/// Work that is started at certain times.
pub const JOBS: [Job; 1] = [Job {
    domain: Domain::Rbms,
    name: "refresh-tables",
    overdue_after: DAILY,
    run: |state| refresh_tables(state, false).boxed(),
    preview: |state| refresh_tables(state, true).boxed(),
}];

/// A table that could not be copied is in the answer and in the log. The job is only a failure when no table could be looked at.
async fn refresh_tables(state: AppState, is_preview: bool) -> Result<Value, AppError> {
    let rbms = state.apps.rbms.with_database(state.app_databases.jobs.clone());
    let options = RefreshOptions {
        is_preview,
        ..RefreshOptions::default()
    };
    let tables = rbms.refresh_tables(options).await;
    let tables = tables.map_err(|error| AppError::InternalError(format!("{error:?}").into()))?;
    to_result(json!({ "tables": tables }))
}

/// Every file has the routes of one bundle and names whole paths, so that nobody has to change this one. Parameters at the same place
/// need the same name everywhere: `{hash}`, `{playerId}`, `{courseHash}`, `{tableId}`, `{folderId}`, `{scoreId}`, `{id}`.
pub fn router(state: &AppState) -> Router<AppState> {
    Router::new()
        .merge(system::router())
        .merge(account::router())
        .merge(link::router())
        .merge(play::router())
        .merge(table::router())
        .merge(course::router())
        .merge(ai::router())
        .merge(ai_record::router())
        .merge(ai_play::router())
        .merge(folder::router())
        .merge(trace::router())
        .merge(browse::router())
        .merge(dashboard::router())
        .merge(training::router())
        .fallback(async || answer(AppError::NotFound))
        .method_not_allowed_fallback(async || answer(AppError::MethodNotAllowed))
        .layer(from_fn_with_state(state.clone(), refuse_foreign_origin))
}

async fn refuse_foreign_origin(State(state): State<AppState>, request: Request, next: Next) -> Result<Response> {
    check_origin(address(&state)?, request.method(), request.headers())?;
    Ok(next.run(request).await)
}
