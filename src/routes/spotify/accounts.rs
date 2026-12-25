use axum::{extract::State, response::Response};
use serde::Serialize;

use crate::{
    error::{AppError, Result},
    extract::{CurrentUser, Id, ValidJson, ValidQuery},
    response::Success,
    routes::connection::{CallbackQuery, ConnectQuery, redirect_to},
    signed_state::requested_redirect,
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

pub async fn list(CurrentUser(user): CurrentUser, State(spotify): State<Spotify>) -> Result<Success<Vec<SpotifyAccount>>> {
    Ok(Success(spotify.accounts(&user.id).await?))
}

/// Browsers open this address themselves, so those who have to sign in first are sent somewhere where they can.
pub async fn connect(
    user: Option<CurrentUser>,
    State(spotify): State<Spotify>,
    ValidQuery(query): ValidQuery<ConnectQuery>,
) -> Result<Response> {
    let Some(CurrentUser(user)) = user else {
        let address = spotify.sign_in_to_connect(query.redirect).ok_or(AppError::Unauthorized)?;
        return Ok(redirect_to(&address));
    };
    let url = spotify.authorization_url(user.id, query.redirect)?;
    Ok(redirect_to(url.as_str()))
}

pub async fn finish_connecting(
    user: Option<CurrentUser>,
    State(spotify): State<Spotify>,
    ValidQuery(query): ValidQuery<CallbackQuery>,
) -> Result<Response> {
    let address = match user {
        Some(CurrentUser(user)) => spotify.finish_connecting(&user.id, query.code(), query.state()).await,
        None => spotify
            .sign_in_to_connect(requested_redirect(query.state()))
            .ok_or(AppError::Unauthorized)?,
    };
    Ok(redirect_to(&address))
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
