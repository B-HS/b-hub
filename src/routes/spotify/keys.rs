use axum::extract::State;

use super::accounts::Deleted;
use crate::{
    error::Result,
    extract::{CurrentUser, Id, ValidJson},
    response::Success,
    spotify::{CreatedKey, KeySummary, NewKey, Spotify},
};

pub async fn list(CurrentUser(user): CurrentUser, State(spotify): State<Spotify>) -> Result<Success<Vec<KeySummary>>> {
    Ok(Success(spotify.keys(&user.id).await?))
}

pub async fn create(
    CurrentUser(user): CurrentUser,
    State(spotify): State<Spotify>,
    ValidJson(new): ValidJson<NewKey>,
) -> Result<Success<CreatedKey>> {
    spotify.create_key(&user.id, new).await.map(Success)
}

pub async fn remove(CurrentUser(user): CurrentUser, State(spotify): State<Spotify>, Id(id): Id) -> Result<Success<Deleted>> {
    spotify.delete_key(id, &user.id).await?;
    Ok(Success(Deleted { deleted: true }))
}
