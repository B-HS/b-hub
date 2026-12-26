//! What everybody may read on the pages.

use axum::{Router, extract::State, routing::get};

use crate::{
    AppState,
    extract::ForwardedFor,
    rbms::{
        Paged, Rbms, Result,
        browse::{
            Totals,
            activity::{Activity, ActivityQuery, RecentQuery},
            chart::{ChartBoard, ChartBoardQuery, ChartMeta, SearchQuery},
            leaderboard::{LeaderboardQuery, ListedPlayer},
            player::{PlayDays, PlayerStats},
        },
        extract::{RbmsPath, RbmsQuery},
        limits::Limit,
        rating::PlayerRating,
    },
    response::Success,
    time::Timestamp,
};

/// A query that is only looked at after the request was counted.
type Query<T> = Result<RbmsQuery<T>>;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/fe/charts/search", get(search_charts))
        .route("/fe/charts/{hash}/leaderboard", get(show_chart))
        .route("/fe/activity/recent", get(latest_activity))
        .route("/fe/stats/summary", get(totals))
        .route("/fe/leaderboards/players", get(leaderboard))
        .route("/fe/players/{playerId}/recent", get(player_activity))
        .route("/fe/players/{playerId}/stats", get(player_stats))
        .route("/fe/players/{playerId}/rating", get(player_rating))
        .route("/fe/players/{playerId}/play-days", get(player_play_days))
}

async fn search_charts(State(rbms): State<Rbms>, client: ForwardedFor, query: Query<SearchQuery>) -> Result<Paged<ChartMeta>> {
    rbms.limits.count_visitor(Limit::PublicRead, &client)?;
    rbms.search_charts(&query?.0).await
}

async fn show_chart(
    State(rbms): State<Rbms>,
    client: ForwardedFor,
    query: Query<ChartBoardQuery>,
    hash: Result<RbmsPath<String>>,
) -> Result<Success<ChartBoard>> {
    rbms.limits.count_visitor(Limit::PublicRead, &client)?;
    let (RbmsQuery(query), RbmsPath(hash)) = (query?, hash?);
    Ok(Success(rbms.chart_board(&hash, &query).await?))
}

async fn latest_activity(State(rbms): State<Rbms>, client: ForwardedFor, query: Query<ActivityQuery>) -> Result<Success<Vec<Activity>>> {
    rbms.limits.count_visitor(Limit::PublicRead, &client)?;
    Ok(Success(rbms.latest_activity(query?.0.limit).await?))
}

async fn totals(State(rbms): State<Rbms>, client: ForwardedFor) -> Result<Success<Totals>> {
    rbms.limits.count_visitor(Limit::PublicRead, &client)?;
    Ok(Success(rbms.totals().await?))
}

async fn leaderboard(State(rbms): State<Rbms>, client: ForwardedFor, query: Query<LeaderboardQuery>) -> Result<Paged<ListedPlayer>> {
    rbms.limits.count_visitor(Limit::PublicRead, &client)?;
    rbms.list_players(&query?.0).await
}

async fn player_activity(
    State(rbms): State<Rbms>,
    client: ForwardedFor,
    query: Query<RecentQuery>,
    player_id: Result<RbmsPath<String>>,
) -> Result<Paged<Activity>> {
    rbms.limits.count_visitor(Limit::PublicRead, &client)?;
    let RbmsQuery(query) = query?;
    let account = rbms.player(&player_id?.0).await?;
    rbms.player_activity(&account.id, &query).await
}

async fn player_stats(State(rbms): State<Rbms>, client: ForwardedFor, player_id: Result<RbmsPath<String>>) -> Result<Success<PlayerStats>> {
    rbms.limits.count_visitor(Limit::PublicRead, &client)?;
    let account = rbms.player(&player_id?.0).await?;
    Ok(Success(rbms.player_stats(&account.id).await?))
}

async fn player_rating(
    State(rbms): State<Rbms>,
    client: ForwardedFor,
    player_id: Result<RbmsPath<String>>,
) -> Result<Success<PlayerRating>> {
    rbms.limits.count_visitor(Limit::PublicRead, &client)?;
    let account = rbms.player(&player_id?.0).await?;
    Ok(Success(rbms.player_rating(&account.id).await?))
}

async fn player_play_days(
    State(rbms): State<Rbms>,
    client: ForwardedFor,
    player_id: Result<RbmsPath<String>>,
) -> Result<Success<PlayDays>> {
    rbms.limits.count_visitor(Limit::PublicRead, &client)?;
    let account = rbms.player(&player_id?.0).await?;
    Ok(Success(rbms.player_play_days(&account.id, Timestamp::now()).await?))
}

#[cfg(test)]
mod tests;
