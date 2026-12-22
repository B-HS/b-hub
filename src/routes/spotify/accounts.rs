use axum::{
    extract::{Query, State},
    http::{StatusCode, header::LOCATION},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};

use crate::{
    error::Result,
    extract::{CurrentUser, Id, ValidJson},
    response::Success,
    spotify::{AccountChanges, Spotify, SpotifyAccount},
};

#[derive(Serialize)]
pub struct Updated {
    updated: bool,
}

#[derive(Serialize)]
pub struct Deleted {
    pub deleted: bool,
}

#[derive(Deserialize)]
pub struct ConnectQuery {
    redirect: Option<String>,
}

#[derive(Deserialize)]
pub struct CallbackQuery {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}

fn redirect_to(address: &str) -> Response {
    (StatusCode::FOUND, [(LOCATION, address)]).into_response()
}

pub async fn list(CurrentUser(user): CurrentUser, State(spotify): State<Spotify>) -> Result<Success<Vec<SpotifyAccount>>> {
    Ok(Success(spotify.accounts(&user.id).await?))
}

pub async fn connect(
    CurrentUser(user): CurrentUser,
    State(spotify): State<Spotify>,
    Query(query): Query<ConnectQuery>,
) -> Result<Response> {
    let url = spotify.authorization_url(user.id, query.redirect)?;
    Ok(redirect_to(url.as_str()))
}

pub async fn finish_connecting(
    CurrentUser(user): CurrentUser,
    State(spotify): State<Spotify>,
    Query(query): Query<CallbackQuery>,
) -> Response {
    let code = query.code.as_deref().filter(|code| !code.is_empty() && query.error.is_none());
    let state = query.state.as_deref().filter(|state| !state.is_empty());
    redirect_to(&spotify.finish_connecting(&user.id, code, state).await)
}

pub async fn show(CurrentUser(user): CurrentUser, State(spotify): State<Spotify>, Id(id): Id) -> Result<Success<SpotifyAccount>> {
    spotify.account(id, &user.id).await.map(Success)
}

pub async fn update(
    CurrentUser(user): CurrentUser,
    State(spotify): State<Spotify>,
    Id(id): Id,
    ValidJson(changes): ValidJson<AccountChanges>,
) -> Result<Success<Updated>> {
    spotify.change_account(id, &user.id, changes).await?;
    Ok(Success(Updated { updated: true }))
}

pub async fn remove(CurrentUser(user): CurrentUser, State(spotify): State<Spotify>, Id(id): Id) -> Result<Success<Deleted>> {
    spotify.delete_account(id, &user.id).await?;
    Ok(Success(Deleted { deleted: true }))
}
