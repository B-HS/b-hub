use axum::extract::State;
use garde::Validate;
use serde::{Deserialize, Serialize};

use super::accounts::Deleted;
use crate::{
    error::Result,
    extract::{CurrentUser, Id, ValidJson},
    response::Success,
    spotify::{CreatedWidgetToken, NewWidgetToken, Spotify, WidgetTokenSummary},
};

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct Activation {
    pub is_active: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivatedToken {
    pub id: i32,
    pub is_active: bool,
}

pub async fn list(CurrentUser(user): CurrentUser, State(spotify): State<Spotify>) -> Result<Success<Vec<WidgetTokenSummary>>> {
    Ok(Success(spotify.widget_tokens(&user.id).await?))
}

pub async fn create(
    CurrentUser(user): CurrentUser,
    State(spotify): State<Spotify>,
    ValidJson(new): ValidJson<NewWidgetToken>,
) -> Result<Success<CreatedWidgetToken>> {
    spotify.create_widget_token(&user.id, new).await.map(Success)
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
