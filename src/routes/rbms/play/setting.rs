//! The settings of the game, which only their player can see.

use axum::{
    Json,
    extract::{Request, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Serialize;

use super::player::require_self;
use crate::{
    rbms::{
        Code, Rbms, Result,
        extract::{Player, RbmsPath, SiteAccount, parse},
        limits::Limit,
        room::Kind,
        setting::{NewSetting, Outcome, Setting, SettingKey, check_name},
    },
    response::Success,
};

#[derive(Serialize)]
pub struct SettingKeys {
    keys: Vec<SettingKey>,
}

#[derive(Serialize)]
struct Stored {
    updated_at: i64,
}

/// The game reads this instead of the usual answer to a failure.
#[derive(Serialize)]
struct Conflict {
    conflict: bool,
    server: Option<Setting>,
}

pub async fn list(State(rbms): State<Rbms>, SiteAccount(account): SiteAccount) -> Result<Success<SettingKeys>> {
    let keys = rbms.setting_keys(&account).await?;
    Ok(Success(SettingKeys { keys }))
}

pub async fn show(
    State(rbms): State<Rbms>,
    Player(account): Player,
    RbmsPath((player_id, name)): RbmsPath<(String, String)>,
) -> Result<Json<Setting>> {
    require_self(&account, &player_id)?;
    let setting = rbms.setting(&account, &name).await?;
    setting.map(Json).ok_or_else(|| Code::IrSettingNotFound.into())
}

pub async fn store(
    State(rbms): State<Rbms>,
    Player(account): Player,
    RbmsPath((player_id, name)): RbmsPath<(String, String)>,
    request: Request,
) -> Result<Response> {
    require_self(&account, &player_id)?;
    rbms.limits.count(Limit::SettingWrite, &account.id)?;
    check_name(&name)?;
    let (body, _place) = rbms.room.receive(Kind::Setting, request).await?;
    let input: NewSetting = parse(&body)?;
    Ok(match rbms.store_setting(&account, &name, &input).await? {
        Outcome::Stored(updated_at) => Json(Stored { updated_at }).into_response(),
        Outcome::Conflict(server) => (StatusCode::CONFLICT, Json(Conflict { conflict: true, server })).into_response(),
    })
}
