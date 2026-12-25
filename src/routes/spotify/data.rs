use axum::{
    extract::{FromRequestParts, Query, State},
    http::request::Parts,
};
use garde::Validate;
use serde::Deserialize;

use crate::{
    AppState,
    error::{AppError, Result},
    extract::{CurrentUser, Reason, ValidQuery, header},
    response::Success,
    spotify::{Access, NowPlaying, Playlists, Spotify},
};

const DEFAULT_LIMIT: u32 = 20;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AccountQuery {
    account_id: Option<i32>,
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct PageQuery {
    #[serde(default = "default_limit")]
    #[garde(range(min = 1, max = 50))]
    limit: u32,
    #[serde(default)]
    offset: u32,
}

fn default_limit() -> u32 {
    DEFAULT_LIMIT
}

/// Programs send a key. Signed-in users name one of their accounts instead.
impl FromRequestParts<AppState> for Access {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self> {
        if let Some(key) = header(&parts.headers, "x-spotify-key").filter(|key| !key.is_empty()) {
            return state.spotify.access_with_key(key).await;
        }
        let CurrentUser(user) = <CurrentUser as FromRequestParts<AppState>>::from_request_parts(parts, state).await?;
        let Query(query) =
            Query::<AccountQuery>::try_from_uri(&parts.uri).map_err(|_| AppError::invalid_field("accountId", Reason::InvalidFormat))?;
        let account_id = query
            .account_id
            .ok_or_else(|| AppError::invalid_field("accountId", Reason::Required))?;
        state.spotify.access_as_user(account_id, &user.id).await
    }
}

pub async fn now_playing(access: Access, State(spotify): State<Spotify>) -> Result<Success<NowPlaying>> {
    spotify.now_playing(access).await.map(Success)
}

pub async fn playlists(
    access: Access,
    State(spotify): State<Spotify>,
    ValidQuery(PageQuery { limit, offset }): ValidQuery<PageQuery>,
) -> Result<Success<Playlists>> {
    spotify.playlists(access, limit, offset).await.map(Success)
}
