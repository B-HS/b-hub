//! What others see of a player, and whom the player looks at.

use axum::{
    Json,
    extract::{Request, State},
};
use serde::Serialize;

use crate::{
    rbms::{
        Account, Code, PlayerProfile, Rbms, Result,
        extract::{Player, RbmsPath, RbmsQuery, read_json},
        limits::Limit,
        rival::{NewRivals, Overtake},
        score::{input::HistoryQuery, record::ScoreRecord},
    },
    time::Timestamp,
};

#[derive(Serialize)]
pub struct Overtakes {
    overtakes: Vec<Overtake>,
}

/// Lets only the player themselves go on.
pub fn require_self(account: &Account, player_id: &str) -> Result<()> {
    if account.login_id == player_id {
        Ok(())
    } else {
        Err(Code::Forbidden.into())
    }
}

pub async fn show(State(rbms): State<Rbms>, RbmsPath(player_id): RbmsPath<String>) -> Result<Json<PlayerProfile>> {
    let account = rbms.player(&player_id).await?;
    Ok(Json(rbms.profile(account).await?))
}

pub async fn history(
    State(rbms): State<Rbms>,
    RbmsQuery(query): RbmsQuery<HistoryQuery>,
    RbmsPath(player_id): RbmsPath<String>,
) -> Result<Json<Vec<ScoreRecord>>> {
    let account = rbms.player(&player_id).await?;
    Ok(Json(rbms.player_history(&account.id, &query).await?))
}

pub async fn rivals(State(rbms): State<Rbms>, RbmsPath(player_id): RbmsPath<String>) -> Result<Json<Vec<PlayerProfile>>> {
    let account = rbms.player(&player_id).await?;
    Ok(Json(rbms.rivals(&account.id).await?))
}

pub async fn replace_rivals(
    State(rbms): State<Rbms>,
    Player(account): Player,
    RbmsPath(player_id): RbmsPath<String>,
    request: Request,
) -> Result<Json<Vec<PlayerProfile>>> {
    require_self(&account, &player_id)?;
    let input: NewRivals = read_json(request).await?;
    rbms.replace_rivals(&account.id, &input.rivals).await?;
    Ok(Json(rbms.rivals(&account.id).await?))
}

pub async fn overtakes(
    State(rbms): State<Rbms>,
    Player(account): Player,
    RbmsPath(player_id): RbmsPath<String>,
) -> Result<Json<Overtakes>> {
    require_self(&account, &player_id)?;
    rbms.limits.count(Limit::RivalOvertakes, &account.id)?;
    let overtakes = rbms.overtakes(&account.id, Timestamp::now()).await?;
    Ok(Json(Overtakes { overtakes }))
}
