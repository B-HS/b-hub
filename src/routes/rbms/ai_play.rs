//! What the AI makes of single plays. Reading never asks an AI service, and each `POST` asks one at most once.

#[cfg(test)]
mod tests;

use axum::{
    Router,
    extract::{DefaultBodyLimit, Request, State},
    response::IntoResponse,
    routing::get,
};

use crate::{
    AppState,
    rbms::{
        Rbms, RbmsError, Result,
        ai::{CompareQuery, Language, Shown},
        extract::{RbmsPath, RbmsQuery, SiteAccount, read_json},
        limits::{Limit, body},
    },
};

const MAX_SCORE_ID_LENGTH: usize = 36;

/// A part of the path that is only looked at after the request was counted.
type ScoreId = Result<RbmsPath<String>>;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/fe/me/ai/report", get(show_report).post(write_report))
        .route("/fe/me/ai/judge-habit", get(show_habit).post(explain_habit))
        .route("/fe/me/ai/gauge-advice", get(show_gauge_advice).post(give_gauge_advice))
        .route("/fe/me/ai/plays/{scoreId}/coach", get(show_coach).post(coach))
        .route("/fe/me/ai/plays/{scoreId}/compare", get(show_comparison).post(explain_comparison))
        .route("/fe/me/ai/profile", get(show_profile))
        .layer(DefaultBodyLimit::max(body::AI))
}

/// Every feature has a limit of its own for reading and one for asking.
fn count(rbms: &Rbms, limit: Limit, account_id: &str, feature: &str) -> Result<()> {
    rbms.limits.count(limit, &format!("{account_id} {feature}"))
}

fn read_score_id(id: ScoreId) -> Result<String> {
    let RbmsPath(id) = id?;
    let is_known = |byte: u8| byte.is_ascii_alphanumeric() || b"-_".contains(&byte);
    if (1..=MAX_SCORE_ID_LENGTH).contains(&id.len()) && id.bytes().all(is_known) {
        Ok(id)
    } else {
        Err(RbmsError::invalid("scoreId", "invalid_format"))
    }
}

async fn show_report(State(rbms): State<Rbms>, SiteAccount(account): SiteAccount, language: Language) -> Result<impl IntoResponse> {
    count(&rbms, Limit::AiFeature, &account.id, "report")?;
    rbms.play_report(&account.id, language).await
}

async fn write_report(State(rbms): State<Rbms>, SiteAccount(account): SiteAccount, language: Language) -> Result<impl IntoResponse> {
    count(&rbms, Limit::AiFeatureRun, &account.id, "report")?;
    rbms.interpret_play_report(&account.id, language).await
}

async fn show_habit(State(rbms): State<Rbms>, SiteAccount(account): SiteAccount, language: Language) -> Result<impl IntoResponse> {
    count(&rbms, Limit::AiFeature, &account.id, "judge-habit")?;
    rbms.judge_habit(&account.id, language).await
}

async fn explain_habit(State(rbms): State<Rbms>, SiteAccount(account): SiteAccount, language: Language) -> Result<impl IntoResponse> {
    count(&rbms, Limit::AiFeatureRun, &account.id, "judge-habit")?;
    rbms.interpret_judge_habit(&account.id, language).await
}

async fn show_gauge_advice(State(rbms): State<Rbms>, SiteAccount(account): SiteAccount, language: Language) -> Result<impl IntoResponse> {
    count(&rbms, Limit::AiFeature, &account.id, "gauge-advice")?;
    rbms.gauge_advice(&account.id, language).await
}

async fn give_gauge_advice(State(rbms): State<Rbms>, SiteAccount(account): SiteAccount, language: Language) -> Result<impl IntoResponse> {
    count(&rbms, Limit::AiFeatureRun, &account.id, "gauge-advice")?;
    rbms.interpret_gauge_advice(&account.id, language).await
}

async fn show_coach(
    State(rbms): State<Rbms>,
    SiteAccount(account): SiteAccount,
    score_id: ScoreId,
    language: Language,
) -> Result<impl IntoResponse> {
    count(&rbms, Limit::AiFeature, &account.id, "coach")?;
    rbms.replay_coach(&account.id, &read_score_id(score_id)?, language).await
}

async fn coach(
    State(rbms): State<Rbms>,
    SiteAccount(account): SiteAccount,
    score_id: ScoreId,
    language: Language,
) -> Result<impl IntoResponse> {
    count(&rbms, Limit::AiFeatureRun, &account.id, "coach")?;
    rbms.interpret_replay_coach(&account.id, &read_score_id(score_id)?, language).await
}

async fn show_comparison(
    State(rbms): State<Rbms>,
    SiteAccount(account): SiteAccount,
    score_id: ScoreId,
    query: Result<RbmsQuery<CompareQuery>>,
    language: Language,
) -> Result<impl IntoResponse> {
    count(&rbms, Limit::AiFeature, &account.id, "compare")?;
    let score_id = read_score_id(score_id)?;
    rbms.play_comparison(&account, &score_id, &query?.0, language).await
}

async fn explain_comparison(
    State(rbms): State<Rbms>,
    SiteAccount(account): SiteAccount,
    score_id: ScoreId,
    language: Language,
    request: Request,
) -> Result<impl IntoResponse> {
    count(&rbms, Limit::AiFeatureRun, &account.id, "compare")?;
    let score_id = read_score_id(score_id)?;
    let query: CompareQuery = read_json(request).await?;
    rbms.interpret_play_comparison(&account, &score_id, &query, language).await
}

/// The weaknesses and strengths of the player. No AI is asked for them.
async fn show_profile(State(rbms): State<Rbms>, SiteAccount(account): SiteAccount) -> Result<impl IntoResponse> {
    count(&rbms, Limit::AiFeature, &account.id, "profile")?;
    Ok(Shown(rbms.weakness_profile(&account.id).await?.profile))
}
