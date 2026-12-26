//! What the AI makes of all results of a player: recommendations, practice folders, goals, the summary of a week, and questions.
//!
//! A `GET` shows what the server works out together with the last answer of the AI. Only a `POST` asks the AI.

use axum::{
    Router,
    extract::{DefaultBodyLimit, Request, State},
    http::{StatusCode, header::CONTENT_TYPE},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};
use serde::Serialize;

use crate::{
    AppState,
    javascript::json,
    rbms::{
        Code, Rbms, RbmsError, Result,
        ai::{
            Language,
            record::{
                goal::{GoalParams, is_goal_id},
                practice_folder::{FolderOutcome, NewPracticeFolder, PracticeSource},
                recommend::TableQuery,
                record_query::{AskedQuestion, Search},
                weekly::WeekQuery,
            },
        },
        extract::{RbmsPath, RbmsQuery, SiteAccount, parse, read_body, read_json},
        limits::{Limit, body},
    },
};

const RECOMMEND: &str = "recommend";
const PRACTICE: &str = "practice";
const GOAL: &str = "goal";
const WEEKLY: &str = "weekly";

pub fn router() -> Router<AppState> {
    let small = Router::new()
        .route("/fe/me/ai/recommend", get(show_recommendations).post(interpret_recommendations))
        .route("/fe/me/ai/practice-folder/preview", post(suggest_folder))
        .route("/fe/me/ai/goals", get(list_goals).post(add_goal))
        .route("/fe/me/ai/goals/{goalId}", delete(archive_goal))
        .route("/fe/me/ai/goals/{goalId}/plan", get(show_plan).post(plan_goal))
        .route("/fe/me/ai/weekly", get(show_week).post(review_week))
        .route("/fe/me/ai/record-query", post(ask))
        .layer(DefaultBodyLimit::max(body::AI));
    let folder = Router::new()
        .route("/fe/me/ai/practice-folder", get(show_folder).post(store_folder))
        .layer(DefaultBodyLimit::max(body::AI_PRACTICE_FOLDER));
    let search = Router::new()
        .route("/fe/me/ai/record-query/run", post(search))
        .layer(DefaultBodyLimit::max(body::AI_RECORD_QUERY));
    Router::new().merge(small).merge(folder).merge(search)
}

#[derive(Serialize)]
struct Envelope<'a, T> {
    success: bool,
    data: &'a T,
}

/// Wraps an answer whose numbers are written like the original wrote them, where `2.0` is `2`.
fn answer<T: Serialize>(status: StatusCode, data: &T) -> Result<Response> {
    let body = serde_json::to_value(Envelope { success: true, data }).map_err(|error| RbmsError::internal(error.to_string()))?;
    Ok((status, [(CONTENT_TYPE, "application/json")], json::to_string(&body)).into_response())
}

fn count_read(rbms: &Rbms, account_id: &str, feature: &str) -> Result<()> {
    rbms.limits.count(Limit::AiFeature, &format!("{account_id} {feature}"))
}

fn count_run(rbms: &Rbms, account_id: &str, feature: &str) -> Result<()> {
    rbms.limits.count(Limit::AiFeatureRun, &format!("{account_id} {feature}"))
}

fn check_goal_id(id: &str) -> Result<()> {
    if is_goal_id(id) {
        Ok(())
    } else {
        Err(RbmsError::from(Code::ValidationError).with_field("goalId"))
    }
}

async fn show_recommendations(
    State(rbms): State<Rbms>,
    SiteAccount(account): SiteAccount,
    language: Language,
    query: Result<RbmsQuery<TableQuery>>,
) -> Result<Response> {
    count_read(&rbms, &account.id, RECOMMEND)?;
    let RbmsQuery(TableQuery { table }) = query?;
    answer(
        StatusCode::OK,
        &rbms.recommendations(&account.id, table.as_deref(), language).await?,
    )
}

async fn interpret_recommendations(
    State(rbms): State<Rbms>,
    SiteAccount(account): SiteAccount,
    language: Language,
    request: Request,
) -> Result<Response> {
    count_run(&rbms, &account.id, RECOMMEND)?;
    let TableQuery { table } = read_json(request).await?;
    let interpreted = rbms.interpret_recommendations(&account.id, table.as_deref(), language).await?;
    answer(StatusCode::OK, &interpreted)
}

async fn show_folder(
    State(rbms): State<Rbms>,
    SiteAccount(account): SiteAccount,
    language: Language,
    query: Result<RbmsQuery<PracticeSource>>,
) -> Result<Response> {
    count_read(&rbms, &account.id, PRACTICE)?;
    let RbmsQuery(source) = query?;
    answer(StatusCode::OK, &rbms.practice_source(&account.id, &source, language).await?)
}

async fn suggest_folder(
    State(rbms): State<Rbms>,
    SiteAccount(account): SiteAccount,
    language: Language,
    request: Request,
) -> Result<Response> {
    count_run(&rbms, &account.id, PRACTICE)?;
    let source: PracticeSource = read_json(request).await?;
    answer(StatusCode::OK, &rbms.suggest_practice_folder(&account.id, &source, language).await?)
}

async fn store_folder(State(rbms): State<Rbms>, SiteAccount(account): SiteAccount, request: Request) -> Result<Response> {
    rbms.limits.count(Limit::FolderWrite, &account.id)?;
    let body = read_body(request).await?;
    let (source, folder): (PracticeSource, NewPracticeFolder) = (parse(&body)?, parse(&body)?);
    let stored = rbms.store_practice_folder(&account.id, &source, &folder).await?;
    let status = match stored.outcome {
        FolderOutcome::Created => StatusCode::CREATED,
        FolderOutcome::Updated => StatusCode::OK,
    };
    answer(status, &stored)
}

async fn list_goals(State(rbms): State<Rbms>, SiteAccount(account): SiteAccount) -> Result<Response> {
    count_read(&rbms, &account.id, GOAL)?;
    answer(StatusCode::OK, &rbms.goals(&account.id).await?)
}

async fn add_goal(State(rbms): State<Rbms>, SiteAccount(account): SiteAccount, request: Request) -> Result<Response> {
    rbms.limits.count(Limit::AiSettingWrite, &account.id)?;
    let goal = GoalParams::read(&read_body(request).await?)?;
    answer(StatusCode::CREATED, &rbms.add_goal(&account.id, goal).await?)
}

async fn archive_goal(
    State(rbms): State<Rbms>,
    SiteAccount(account): SiteAccount,
    RbmsPath(goal_id): RbmsPath<String>,
) -> Result<StatusCode> {
    rbms.limits.count(Limit::AiSettingWrite, &account.id)?;
    check_goal_id(&goal_id)?;
    rbms.archive_goal(&account.id, &goal_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn show_plan(
    State(rbms): State<Rbms>,
    SiteAccount(account): SiteAccount,
    language: Language,
    RbmsPath(goal_id): RbmsPath<String>,
) -> Result<Response> {
    count_read(&rbms, &account.id, GOAL)?;
    check_goal_id(&goal_id)?;
    answer(StatusCode::OK, &rbms.goal_plan(&account.id, &goal_id, language).await?)
}

async fn plan_goal(
    State(rbms): State<Rbms>,
    SiteAccount(account): SiteAccount,
    language: Language,
    RbmsPath(goal_id): RbmsPath<String>,
) -> Result<Response> {
    count_run(&rbms, &account.id, GOAL)?;
    check_goal_id(&goal_id)?;
    answer(StatusCode::OK, &rbms.plan_goal(&account.id, &goal_id, language).await?)
}

async fn show_week(
    State(rbms): State<Rbms>,
    SiteAccount(account): SiteAccount,
    language: Language,
    query: Result<RbmsQuery<WeekQuery>>,
) -> Result<Response> {
    count_read(&rbms, &account.id, WEEKLY)?;
    let RbmsQuery(WeekQuery { week }) = query?;
    answer(StatusCode::OK, &rbms.week(&account.id, week.as_deref(), language).await?)
}

async fn review_week(
    State(rbms): State<Rbms>,
    SiteAccount(account): SiteAccount,
    language: Language,
    request: Request,
) -> Result<Response> {
    count_run(&rbms, &account.id, WEEKLY)?;
    let WeekQuery { week } = read_json(request).await?;
    answer(StatusCode::OK, &rbms.review_week(&account.id, week.as_deref(), language).await?)
}

async fn ask(State(rbms): State<Rbms>, SiteAccount(account): SiteAccount, language: Language, request: Request) -> Result<Response> {
    rbms.limits.count(Limit::AiRecordQuery, &account.id)?;
    let AskedQuestion { question } = read_json(request).await?;
    answer(StatusCode::OK, &rbms.ask_records(&account.id, &question, language).await?)
}

async fn search(State(rbms): State<Rbms>, SiteAccount(account): SiteAccount, request: Request) -> Result<Response> {
    rbms.limits.count(Limit::AiRecordQueryRun, &account.id)?;
    let search: Search = read_json(request).await?;
    answer(StatusCode::OK, &rbms.search_records(&account.id, search).await?)
}

#[cfg(test)]
mod tests;
