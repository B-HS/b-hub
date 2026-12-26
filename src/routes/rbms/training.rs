//! Charts that are made for one player. Whoever knows the id of one can download it, because the game sends no token for that.

use axum::{
    Router,
    extract::{DefaultBodyLimit, Request, State},
    http::{
        StatusCode,
        header::{CONTENT_DISPOSITION, CONTENT_TYPE},
    },
    response::{IntoResponse, Response},
    routing::get,
};

use crate::{
    AppState,
    extract::ForwardedFor,
    rbms::{
        Result, address,
        ai::Language,
        extract::{RbmsPath, SiteAccount, read_json},
        limits::{Limit, body},
        training::{ChartDetail, ChartList, CompletedRemoval, Removal, Shown, is_chart_id, missing},
    },
};

/// An id that cannot be read is that of no chart.
type Id = Result<RbmsPath<String>>;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/fe/me/ai/training-charts", get(list).post(create))
        .route("/fe/me/ai/training-charts/{id}", get(show).delete(remove))
        .route("/fe/me/ai/training-charts/{id}/removal", get(show_removal))
        .layer(DefaultBodyLimit::max(body::TRAINING))
        .route("/training/{id}/chart.zip", get(download))
}

fn read_id(id: Id) -> Result<String> {
    match id {
        Ok(RbmsPath(id)) if is_chart_id(&id) => Ok(id),
        _ => Err(missing()),
    }
}

/// The address of the pages, which the game keeps as a part of that of a download.
fn origin(state: &AppState) -> Result<String> {
    Ok(address(state)?.page(None).origin().ascii_serialization())
}

async fn list(State(state): State<AppState>, SiteAccount(account): SiteAccount) -> Result<Shown<ChartList>> {
    let rbms = &state.apps.rbms;
    rbms.limits.count(Limit::AiTraining, &account.id)?;
    Ok(Shown(rbms.training_charts(&account.id, &origin(&state)?).await?))
}

async fn create(
    State(state): State<AppState>,
    SiteAccount(account): SiteAccount,
    language: Language,
    request: Request,
) -> Result<(StatusCode, Shown<ChartDetail>)> {
    let rbms = &state.apps.rbms;
    rbms.limits.count(Limit::AiTraining, &account.id)?;
    let request = read_json(request).await?;
    let origin = origin(&state)?;
    let created = rbms.create_training_chart(&account.id, request, language, &origin).await?;
    Ok((StatusCode::CREATED, Shown(created)))
}

async fn show(State(state): State<AppState>, SiteAccount(account): SiteAccount, id: Id) -> Result<Shown<ChartDetail>> {
    let rbms = &state.apps.rbms;
    rbms.limits.count(Limit::AiTraining, &account.id)?;
    let id = read_id(id)?;
    Ok(Shown(rbms.training_chart(&account.id, &id, &origin(&state)?).await?))
}

async fn show_removal(State(state): State<AppState>, SiteAccount(account): SiteAccount, id: Id) -> Result<Shown<Removal>> {
    let rbms = &state.apps.rbms;
    rbms.limits.count(Limit::AiTraining, &account.id)?;
    Ok(Shown(rbms.training_removal(&account.id, &read_id(id)?).await?))
}

async fn remove(State(state): State<AppState>, SiteAccount(account): SiteAccount, id: Id) -> Result<Shown<CompletedRemoval>> {
    let rbms = &state.apps.rbms;
    rbms.limits.count(Limit::AiTraining, &account.id)?;
    Ok(Shown(rbms.remove_training_chart(&account.id, &read_id(id)?).await?))
}

async fn download(State(state): State<AppState>, client: ForwardedFor, id: Id) -> Result<Response> {
    let rbms = &state.apps.rbms;
    rbms.limits.count_client(Limit::TrainingDownload, &client)?;
    let archive = rbms.training_archive(&read_id(id)?).await?;
    let headers = [
        (CONTENT_TYPE, "application/zip".to_owned()),
        (CONTENT_DISPOSITION, format!("attachment; filename=\"{}\"", archive.name)),
    ];
    Ok((headers, archive.bytes).into_response())
}

#[cfg(test)]
mod tests;
