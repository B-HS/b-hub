//! Scores, replays, rankings, rivals, settings, builds and excluded charts.

mod admin;
mod chart;
mod player;
mod setting;
#[cfg(test)]
mod tests;

use axum::{
    Router,
    extract::DefaultBodyLimit,
    http::{HeaderMap, StatusCode, header::USER_AGENT},
    routing::{get, post, put},
};

use crate::{AppState, rbms::limits::body};

pub use player::require_self;

/// How something that was sent is answered: it is new, or it was stored before.
pub const fn status_of(is_new: bool) -> StatusCode {
    if is_new { StatusCode::CREATED } else { StatusCode::OK }
}

pub fn user_agent(headers: &HeaderMap) -> Option<String> {
    let agent = headers.get(USER_AGENT)?;
    Some(String::from_utf8_lossy(agent.as_bytes()).into_owned())
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/scores", post(chart::submit_score).layer(DefaultBodyLimit::max(body::SCORE)))
        .route("/charts/{hash}/ranking", get(chart::ranking))
        .route("/charts/{hash}/best", get(chart::best))
        .route(
            "/charts/{hash}/replays",
            get(chart::replays)
                .post(chart::upload_replay)
                .layer(DefaultBodyLimit::max(body::REPLAY)),
        )
        .route("/replays/{id}", get(chart::replay))
        .route("/players/{playerId}", get(player::show))
        .route("/players/{playerId}/scores", get(player::history))
        .route(
            "/players/{playerId}/rivals",
            get(player::rivals)
                .put(player::replace_rivals)
                .layer(DefaultBodyLimit::max(body::RIVALS)),
        )
        .route("/players/{playerId}/rival-overtakes", get(player::overtakes))
        .route(
            "/players/{playerId}/settings/{name}",
            get(setting::show).put(setting::store).layer(DefaultBodyLimit::max(body::SETTING)),
        )
        .route("/fe/me/settings", get(setting::list))
        .route(
            "/admin/builds",
            get(admin::builds)
                .post(admin::store_build)
                .layer(DefaultBodyLimit::max(body::BUILD)),
        )
        .route(
            "/admin/chart-blocklist",
            put(admin::block_charts)
                .get(admin::blocked_sources)
                .layer(DefaultBodyLimit::max(body::CHART_BLOCKLIST)),
        )
}
