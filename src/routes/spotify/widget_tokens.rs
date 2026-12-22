use axum::extract::State;
use garde::Validate;
use serde::{Deserialize, Serialize};

use super::accounts::Deleted;
use crate::{
    error::Result,
    extract::{CurrentUser, Id, ValidJson},
    response::Success,
    spotify::{NewCredential, Spotify, WidgetTokenSummary},
};

#[derive(Serialize)]
pub struct CreatedToken {
    token: String,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct Activation {
    is_active: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivatedToken {
    id: i32,
    is_active: bool,
}

pub async fn list(CurrentUser(user): CurrentUser, State(spotify): State<Spotify>) -> Result<Success<Vec<WidgetTokenSummary>>> {
    Ok(Success(spotify.widget_tokens(&user.id).await?))
}

pub async fn create(
    CurrentUser(user): CurrentUser,
    State(spotify): State<Spotify>,
    ValidJson(new): ValidJson<NewCredential>,
) -> Result<Success<CreatedToken>> {
    let token = spotify.create_widget_token(&user.id, new).await?;
    Ok(Success(CreatedToken { token }))
}

pub async fn activate(
    CurrentUser(user): CurrentUser,
    State(spotify): State<Spotify>,
    Id(id): Id,
    ValidJson(Activation { is_active }): ValidJson<Activation>,
) -> Result<Success<ActivatedToken>> {
    spotify.activate_widget_token(id, &user.id, is_active).await?;
    Ok(Success(ActivatedToken { id, is_active }))
}

pub async fn remove(CurrentUser(user): CurrentUser, State(spotify): State<Spotify>, Id(id): Id) -> Result<Success<Deleted>> {
    spotify.delete_widget_token(id, &user.id).await?;
    Ok(Success(Deleted { deleted: true }))
}
