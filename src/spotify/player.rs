use std::time::Duration;

use chrono::TimeDelta;
use reqwest::{Response, StatusCode, header::RETRY_AFTER};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use super::Spotify;
use crate::{
    error::{AppError, Result},
    time::Timestamp,
    token,
};

const API_URL: &str = "https://api.spotify.com/v1";
const TOKEN_URL: &str = "https://accounts.spotify.com/api/token";
/// Tokens that expire within this time are renewed before they are used.
const RENEWAL_MARGIN: TimeDelta = TimeDelta::minutes(5);
const LAST_USED_PRECISION: TimeDelta = TimeDelta::minutes(5);
const MAX_RETRIES: usize = 3;
const MAX_WAIT: Duration = Duration::from_secs(3);
const DEFAULT_WAIT: Duration = Duration::from_secs(1);
/// What Spotify calls a refresh token that it will never accept again, for example because the user has withdrawn the permission.
const REVOKED: &str = "invalid_grant";

/// Permission to use the Spotify account of a user.
pub struct Access {
    /// The identity that holds the tokens. Accounts lose it when it is unlinked.
    oauth_account_id: String,
    access_token: String,
    refresh_token: Option<String>,
    expires_at: Option<Timestamp>,
}

struct AccessRow {
    is_active: bool,
    oauth_account_id: Option<String>,
    access_token: Option<String>,
    refresh_token: Option<String>,
    expires_at: Option<Timestamp>,
}

impl TryFrom<AccessRow> for Access {
    type Error = AppError;

    fn try_from(row: AccessRow) -> Result<Self> {
        let oauth_account_id = row
            .oauth_account_id
            .filter(|_| row.is_active)
            .ok_or(AppError::SpotifyAccountNotFound)?;
        Ok(Self {
            oauth_account_id,
            access_token: row
                .access_token
                .ok_or_else(|| AppError::SpotifyApiError("the account has no access token".to_owned()))?,
            refresh_token: row.refresh_token,
            expires_at: row.expires_at,
        })
    }
}

#[derive(Deserialize)]
struct RenewedToken {
    access_token: String,
    expires_in: i64,
    refresh_token: Option<String>,
}

#[derive(Default, Deserialize)]
struct Refusal {
    error: String,
}

/// Why an access token could not be renewed.
#[derive(Debug, thiserror::Error)]
enum RenewalError {
    /// Spotify will not accept the refresh token again either.
    #[error("Spotify does not accept the refresh token any more")]
    Revoked,
    #[error(transparent)]
    Failed(#[from] AppError),
}

impl From<RenewalError> for AppError {
    fn from(error: RenewalError) -> Self {
        match error {
            RenewalError::Revoked => failed(error),
            RenewalError::Failed(error) => error,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NowPlaying {
    pub is_playing: bool,
    pub track: Option<Track>,
    last_played_at: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub name: String,
    pub artist: String,
    pub album: String,
    pub album_art: Option<String>,
    external_url: Option<String>,
    duration_ms: u64,
    progress_ms: Option<u64>,
}

#[derive(Serialize)]
pub struct Playlists {
    items: Vec<Playlist>,
    total: u64,
    limit: u64,
    offset: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Playlist {
    id: String,
    name: String,
    description: Option<String>,
    image_url: Option<String>,
    track_count: u64,
    is_public: bool,
    external_url: Option<String>,
}

/// What Spotify sends. It leaves out or nulls whatever it does not know.
mod api {
    use serde::Deserialize;

    #[derive(Deserialize)]
    pub struct CurrentlyPlaying {
        pub is_playing: Option<bool>,
        pub item: Option<Track>,
        pub progress_ms: Option<u64>,
    }

    #[derive(Deserialize)]
    pub struct RecentlyPlayed {
        pub items: Option<Vec<PlayedTrack>>,
    }

    #[derive(Deserialize)]
    pub struct PlayedTrack {
        pub track: Track,
        pub played_at: Option<String>,
    }

    #[derive(Deserialize)]
    pub struct Track {
        pub name: Option<String>,
        pub artists: Option<Vec<Artist>>,
        pub album: Option<Album>,
        pub external_urls: Option<ExternalUrls>,
        pub duration_ms: Option<u64>,
    }

    #[derive(Deserialize)]
    pub struct Artist {
        pub name: String,
    }

    #[derive(Deserialize)]
    pub struct Album {
        pub name: Option<String>,
        pub images: Option<Vec<Image>>,
    }

    #[derive(Deserialize)]
    pub struct Image {
        pub url: String,
    }

    #[derive(Deserialize)]
    pub struct ExternalUrls {
        pub spotify: Option<String>,
    }

    #[derive(Deserialize)]
    pub struct Page {
        pub items: Option<Vec<Playlist>>,
        pub total: Option<u64>,
        pub limit: Option<u64>,
        pub offset: Option<u64>,
    }

    #[derive(Deserialize)]
    pub struct Playlist {
        pub id: Option<String>,
        pub name: Option<String>,
        pub description: Option<String>,
        pub images: Option<Vec<Image>>,
        pub tracks: Option<Tracks>,
        pub public: Option<bool>,
        pub external_urls: Option<ExternalUrls>,
    }

    #[derive(Deserialize)]
    pub struct Tracks {
        pub total: Option<u64>,
    }
}

fn first_image(images: Option<Vec<api::Image>>) -> Option<String> {
    images?.into_iter().next().map(|image| image.url)
}

impl From<api::Track> for Track {
    fn from(track: api::Track) -> Self {
        let artists: Vec<_> = track.artists.into_iter().flatten().map(|artist| artist.name).collect();
        let (album, album_art) = track.album.map_or((None, None), |album| (album.name, first_image(album.images)));
        Self {
            name: track.name.unwrap_or_default(),
            artist: artists.join(", "),
            album: album.unwrap_or_default(),
            album_art,
            external_url: track.external_urls.and_then(|urls| urls.spotify),
            duration_ms: track.duration_ms.unwrap_or_default(),
            progress_ms: None,
        }
    }
}

impl From<api::Playlist> for Playlist {
    fn from(playlist: api::Playlist) -> Self {
        Self {
            id: playlist.id.unwrap_or_default(),
            name: playlist.name.unwrap_or_default(),
            description: playlist.description,
            image_url: first_image(playlist.images),
            track_count: playlist.tracks.and_then(|tracks| tracks.total).unwrap_or_default(),
            is_public: playlist.public.unwrap_or_default(),
            external_url: playlist.external_urls.and_then(|urls| urls.spotify),
        }
    }
}

#[expect(clippy::needless_pass_by_value, reason = "errors are passed on by `map_err`")]
fn failed(reason: impl ToString) -> AppError {
    AppError::SpotifyApiError(reason.to_string())
}

async fn read<T: DeserializeOwned>(response: Response) -> Result<T> {
    if !response.status().is_success() {
        return Err(failed(format!("Spotify answered {}", response.status())));
    }
    response.json().await.map_err(failed)
}

impl Spotify {
    /// Lets users access their own accounts.
    pub async fn access_as_user(&self, account_id: i32, user_id: &str) -> Result<Access> {
        sqlx::query_as!(
            AccessRow,
            r#"
            SELECT spotify_accounts.is_active AS "is_active: bool", account.id AS "oauth_account_id?",
                   account.access_token AS "access_token?", account.refresh_token AS "refresh_token?",
                   account.access_token_expires_at AS "expires_at?: Timestamp"
            FROM spotify_accounts
            LEFT JOIN account ON account.id = spotify_accounts.better_auth_account_id
            WHERE spotify_accounts.id = ? AND spotify_accounts.user_id = ?
            "#,
            account_id,
            user_id
        )
        .fetch_optional(&self.database)
        .await?
        .ok_or(AppError::SpotifyAccountNotFound)?
        .try_into()
    }

    /// Lets programs access the account that their key belongs to.
    pub async fn access_with_key(&self, key: &str) -> Result<Access> {
        let now = Timestamp::now();
        let row = sqlx::query!(
            r#"
            SELECT spotify_api_keys.id, spotify_api_keys.last_used_at, spotify_accounts.is_active AS "is_active: bool",
                   account.id AS "oauth_account_id?", account.access_token AS "access_token?",
                   account.refresh_token AS "refresh_token?", account.access_token_expires_at AS "expires_at?: Timestamp"
            FROM spotify_api_keys
            JOIN spotify_accounts ON spotify_accounts.id = spotify_api_keys.spotify_account_id
            LEFT JOIN account ON account.id = spotify_accounts.better_auth_account_id
            WHERE spotify_api_keys.token = ? AND (spotify_api_keys.expires_at IS NULL OR spotify_api_keys.expires_at >= ?)
            "#,
            token::hash(key),
            now
        )
        .fetch_optional(&self.database)
        .await?
        .ok_or(AppError::SpotifyKeyInvalid)?;
        if row.last_used_at.is_none_or(|last| now - last >= LAST_USED_PRECISION) {
            let database = self.database.clone();
            self.background.write("spotify key usage", async move {
                sqlx::query!("UPDATE spotify_api_keys SET last_used_at = ? WHERE id = ?", now, row.id)
                    .execute(&database)
                    .await
                    .map(drop)
            });
        }
        AccessRow {
            is_active: row.is_active,
            oauth_account_id: row.oauth_account_id,
            access_token: row.access_token,
            refresh_token: row.refresh_token,
            expires_at: row.expires_at,
        }
        .try_into()
    }

    /// Lets anyone who knows the address of a widget see what its account is playing.
    pub async fn access_with_widget_token(&self, token: &str) -> Result<Access> {
        let row = sqlx::query!(
            r#"
            SELECT spotify_widget_tokens.is_active AS "is_token_active: bool", spotify_accounts.is_active AS "is_active: bool",
                   account.id AS "oauth_account_id?", account.access_token AS "access_token?",
                   account.refresh_token AS "refresh_token?", account.access_token_expires_at AS "expires_at?: Timestamp"
            FROM spotify_widget_tokens
            JOIN spotify_accounts ON spotify_accounts.id = spotify_widget_tokens.spotify_account_id
            LEFT JOIN account ON account.id = spotify_accounts.better_auth_account_id
            WHERE spotify_widget_tokens.token = ?
            "#,
            token::hash(token)
        )
        .fetch_optional(&self.database)
        .await?
        .ok_or(AppError::SpotifyWidgetTokenNotFound)?;
        if !row.is_token_active {
            return Err(AppError::SpotifyWidgetTokenInactive);
        }
        AccessRow {
            is_active: row.is_active,
            oauth_account_id: row.oauth_account_id,
            access_token: row.access_token,
            refresh_token: row.refresh_token,
            expires_at: row.expires_at,
        }
        .try_into()
    }

    pub async fn check_widget_token(&self, token: &str) -> Result<()> {
        let is_active = sqlx::query_scalar!(
            r#"SELECT is_active AS "is_active: bool" FROM spotify_widget_tokens WHERE token = ?"#,
            token::hash(token)
        )
        .fetch_optional(&self.database)
        .await?
        .ok_or(AppError::SpotifyWidgetTokenNotFound)?;
        if is_active {
            Ok(())
        } else {
            Err(AppError::SpotifyWidgetTokenInactive)
        }
    }

    /// Reports the current track, or the last one when nothing is playing.
    pub async fn now_playing(&self, mut access: Access) -> Result<NowPlaying> {
        let response = self.request(&mut access, "/me/player/currently-playing").await?;
        if !matches!(response.status(), StatusCode::NO_CONTENT | StatusCode::ACCEPTED) {
            let current: api::CurrentlyPlaying = read(response).await?;
            if let Some(item) = current.item.filter(|_| current.is_playing == Some(true)) {
                return Ok(NowPlaying {
                    is_playing: true,
                    track: Some(Track {
                        progress_ms: current.progress_ms,
                        ..item.into()
                    }),
                    last_played_at: None,
                });
            }
        }
        let recent: api::RecentlyPlayed = read(self.request(&mut access, "/me/player/recently-played?limit=1").await?).await?;
        let last = recent.items.and_then(|items| items.into_iter().next());
        let (track, last_played_at) = last.map_or((None, None), |last| (Some(last.track.into()), last.played_at));
        Ok(NowPlaying {
            is_playing: false,
            track,
            last_played_at,
        })
    }

    pub async fn playlists(&self, mut access: Access, limit: u32, offset: u32) -> Result<Playlists> {
        let path = format!("/me/playlists?limit={limit}&offset={offset}");
        let page: api::Page = read(self.request(&mut access, &path).await?).await?;
        Ok(Playlists {
            items: page.items.into_iter().flatten().map(Playlist::from).collect(),
            total: page.total.unwrap_or_default(),
            limit: page.limit.unwrap_or(limit.into()),
            offset: page.offset.unwrap_or(offset.into()),
        })
    }

    /// Asks Spotify, renewing refused tokens and waiting for a moment when it receives too many requests.
    async fn request(&self, access: &mut Access, path: &str) -> Result<Response> {
        let is_expiring = access.expires_at.is_some_and(|at| at - Timestamp::now() <= RENEWAL_MARGIN);
        if is_expiring && let Err(error) = self.renew(access).await {
            tracing::warn!(%error, "an access token for Spotify could not be renewed in advance");
        }
        let mut waited = Duration::ZERO;
        for _ in 0..MAX_RETRIES {
            let response = self.send(access, path).await?;
            match response.status() {
                StatusCode::UNAUTHORIZED => {
                    let renewed = self.renew(access).await;
                    if matches!(renewed, Err(RenewalError::Revoked)) {
                        self.unlink(access).await?;
                    }
                    renewed?;
                }
                StatusCode::TOO_MANY_REQUESTS => {
                    let requested = response
                        .headers()
                        .get(RETRY_AFTER)
                        .and_then(|wait| wait.to_str().ok()?.parse().ok());
                    let wait = requested.filter(|wait| *wait > 0).map_or(DEFAULT_WAIT, Duration::from_secs);
                    waited += wait;
                    if waited > MAX_WAIT {
                        return Err(failed("Spotify receives too many requests"));
                    }
                    tokio::time::sleep(wait).await;
                }
                _ => return Ok(response),
            }
        }
        self.send(access, path).await
    }

    async fn send(&self, access: &Access, path: &str) -> Result<Response> {
        self.outbound
            .get(format!("{API_URL}{path}"))
            .bearer_auth(&access.access_token)
            .send()
            .await
            .map_err(failed)
    }

    async fn renew(&self, access: &mut Access) -> Result<(), RenewalError> {
        let refresh_token = access
            .refresh_token
            .as_deref()
            .ok_or_else(|| failed("the account has no refresh token"))?;
        let credentials = self.credentials.as_deref().ok_or(AppError::ServiceNotConfigured)?;
        let response = self
            .outbound
            .post(TOKEN_URL)
            .basic_auth(&credentials.client_id, Some(&credentials.client_secret))
            .form(&[("grant_type", "refresh_token"), ("refresh_token", refresh_token)])
            .send()
            .await
            .map_err(failed)?;
        let status = response.status();
        if status == StatusCode::BAD_REQUEST {
            let Refusal { error } = response.json().await.unwrap_or_default();
            return Err(if error == REVOKED {
                RenewalError::Revoked
            } else {
                failed(format!("Spotify answered {status}: {error}")).into()
            });
        }
        let renewed: RenewedToken = read(response).await?;
        let now = Timestamp::now();
        let expires_at = now + TimeDelta::seconds(renewed.expires_in);
        sqlx::query!(
            "
            UPDATE account
            SET access_token = ?, refresh_token = COALESCE(?, refresh_token), access_token_expires_at = ?, updated_at = ?
            WHERE id = ?
            ",
            renewed.access_token,
            renewed.refresh_token,
            expires_at,
            now,
            access.oauth_account_id
        )
        .execute(&self.database)
        .await
        .map_err(AppError::from)?;
        access.access_token = renewed.access_token;
        access.expires_at = Some(expires_at);
        if renewed.refresh_token.is_some() {
            access.refresh_token = renewed.refresh_token;
        }
        Ok(())
    }

    /// Forgets an access token that Spotify accepts no more and that cannot be renewed either, so that the account is shown as not
    /// connected. The user may have connected it again in the meantime, in which case it has another refresh token.
    async fn unlink(&self, access: &Access) -> sqlx::Result<()> {
        sqlx::query!(
            "UPDATE account SET access_token = NULL, updated_at = ? WHERE id = ? AND refresh_token = ?",
            Timestamp::now(),
            access.oauth_account_id,
            access.refresh_token
        )
        .execute(&self.database)
        .await
        .map(drop)
    }
}
