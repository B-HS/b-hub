//! What players see about themselves.

use axum::{Router, extract::State, routing::get};

use crate::{
    AppState,
    rbms::{
        Rbms, Result,
        dashboard::{
            Calendar, CalendarQuery, CourseProgress, Overview, RecentReplays, ReplaysQuery, RivalBoard, RivalsQuery, TableProgress,
        },
        extract::{RbmsPath, RbmsQuery, SiteAccount},
        limits::Limit,
    },
    response::Success,
    time::Timestamp,
};

/// A query that is only looked at after the request was counted.
type Query<T> = Result<RbmsQuery<T>>;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/fe/me/dashboard/overview", get(overview))
        .route("/fe/me/dashboard/calendar", get(calendar))
        .route("/fe/me/dashboard/tables/{tableId}/progress", get(table_progress))
        .route("/fe/me/dashboard/courses", get(courses))
        .route("/fe/me/dashboard/rivals", get(rivals))
        .route("/fe/me/dashboard/replays", get(replays))
}

async fn overview(State(rbms): State<Rbms>, SiteAccount(account): SiteAccount) -> Result<Success<Overview>> {
    rbms.limits.count(Limit::Dashboard, &account.id)?;
    Ok(Success(rbms.overview(&account.id, Timestamp::now()).await?))
}

async fn calendar(State(rbms): State<Rbms>, SiteAccount(account): SiteAccount, query: Query<CalendarQuery>) -> Result<Success<Calendar>> {
    rbms.limits.count(Limit::Dashboard, &account.id)?;
    Ok(Success(rbms.calendar(&account.id, Timestamp::now(), query?.0.days).await?))
}

async fn table_progress(
    State(rbms): State<Rbms>,
    SiteAccount(account): SiteAccount,
    table_id: Result<RbmsPath<String>>,
) -> Result<Success<TableProgress>> {
    rbms.limits.count(Limit::Dashboard, &account.id)?;
    Ok(Success(rbms.table_progress(&account.id, &table_id?.0).await?))
}

async fn courses(State(rbms): State<Rbms>, SiteAccount(account): SiteAccount) -> Result<Success<CourseProgress>> {
    rbms.limits.count(Limit::Dashboard, &account.id)?;
    Ok(Success(rbms.course_progress(&account.id).await?))
}

async fn rivals(State(rbms): State<Rbms>, SiteAccount(account): SiteAccount, query: Query<RivalsQuery>) -> Result<Success<RivalBoard>> {
    rbms.limits.count(Limit::Dashboard, &account.id)?;
    Ok(Success(rbms.rival_board(&account.id, query?.0.limit, Timestamp::now()).await?))
}

async fn replays(
    State(rbms): State<Rbms>,
    SiteAccount(account): SiteAccount,
    query: Query<ReplaysQuery>,
) -> Result<Success<RecentReplays>> {
    rbms.limits.count(Limit::Dashboard, &account.id)?;
    Ok(Success(rbms.recent_replays(&account.id, query?.0.limit).await?))
}

#[cfg(test)]
mod tests;
