use axum::extract::State;
use serde::Serialize;

use super::accounts::Deleted;
use crate::{
    error::Result,
    extract::{CurrentUser, Id, ValidJson},
    response::Success,
    spotify::{KeySummary, NewCredential, Spotify},
};

#[derive(Serialize)]
pub struct CreatedKey {
    key: String,
}

pub async fn list(CurrentUser(user): CurrentUser, State(spotify): State<Spotify>) -> Result<Success<Vec<KeySummary>>> {
    Ok(Success(spotify.keys(&user.id).await?))
}

pub async fn create(
    CurrentUser(user): CurrentUser,
    State(spotify): State<Spotify>,
    ValidJson(new): ValidJson<NewCredential>,
) -> Result<Success<CreatedKey>> {
    let key = spotify.create_key(&user.id, new).await?;
    Ok(Success(CreatedKey { key }))
}

pub async fn remove(CurrentUser(user): CurrentUser, State(spotify): State<Spotify>, Id(id): Id) -> Result<Success<Deleted>> {
    spotify.delete_key(id, &user.id).await?;
    Ok(Success(Deleted { deleted: true }))
}
