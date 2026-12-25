use chrono::TimeDelta;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use url::Url;
use uuid::Uuid;

use super::Spotify;
use crate::{
    error::{AppError, Result, retry_deadlocks},
    signed_state::{self, with_parameter},
    time::Timestamp,
};

const AUTHORIZE_URL: &str = "https://accounts.spotify.com/authorize";
const TOKEN_URL: &str = "https://accounts.spotify.com/api/token";
const PROFILE_URL: &str = "https://api.spotify.com/v1/me";
const CALLBACK_PATH: &str = "/api/spotify/accounts/connect/callback";
const SCOPES: &str = "user-read-currently-playing user-read-playback-state playlist-read-private user-read-recently-played";
pub(super) const PROVIDER: &str = "spotify";
/// The page of the console that lists the connected accounts.
const ACCOUNTS_PAGE: &str = "/manage/connections/spotify";

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct State {
    user_id: String,
    /// Where the user returns to after connecting the account.
    redirect: Option<String>,
}

/// Why an account could not be connected. The code is part of the address to which the user returns.
#[derive(Debug, thiserror::Error)]
pub enum ConnectError {
    #[error("the state is invalid or too old")]
    InvalidState,
    #[error("Spotify refused the connection: {0}")]
    Refused(String),
    #[error(transparent)]
    Internal(#[from] AppError),
}

impl ConnectError {
    fn code(&self) -> &'static str {
        match self {
            Self::InvalidState => "SPOTIFY_OAUTH_STATE_INVALID",
            Self::Refused(_) => "SPOTIFY_OAUTH_EXCHANGE_FAILED",
            Self::Internal(_) => "unknown",
        }
    }
}

impl From<reqwest::Error> for ConnectError {
    fn from(error: reqwest::Error) -> Self {
        Self::Refused(error.to_string())
    }
}

impl From<sqlx::Error> for ConnectError {
    fn from(error: sqlx::Error) -> Self {
        Self::Internal(error.into())
    }
}

#[derive(Deserialize)]
struct Tokens {
    access_token: String,
    refresh_token: Option<String>,
    expires_in: i64,
    scope: Option<String>,
}

#[derive(Deserialize)]
struct Profile {
    id: String,
    display_name: Option<String>,
    email: Option<String>,
}

async fn accepted<T: DeserializeOwned>(response: reqwest::Response) -> Result<T, ConnectError> {
    if !response.status().is_success() {
        return Err(ConnectError::Refused(response.text().await.unwrap_or_default()));
    }
    Ok(response.json().await?)
}

impl Spotify {
    fn destination(&self, requested: Option<String>) -> String {
        self.console.destination(requested, ACCOUNTS_PAGE, &self.public_url)
    }

    /// Where users go who have to sign in before they can connect an account. There is no such place without a console.
    pub fn sign_in_to_connect(&self, redirect: Option<String>) -> Option<String> {
        self.console.detour(&self.destination(redirect))
    }

    /// Creates the address at which users permit access to their account.
    pub fn authorization_url(&self, user_id: String, redirect: Option<String>) -> Result<Url> {
        let credentials = self.credentials.as_deref().ok_or(AppError::ServiceNotConfigured)?;
        let state = State {
            user_id,
            redirect: redirect.filter(|address| self.console.may_return_to(address)),
        };
        let mut url = Url::parse(AUTHORIZE_URL).expect("the address is valid");
        url.query_pairs_mut()
            .append_pair("client_id", &credentials.client_id)
            .append_pair("redirect_uri", &self.public_url.to(CALLBACK_PATH))
            .append_pair("response_type", "code")
            .append_pair("scope", SCOPES)
            .append_pair("state", &signed_state::sign(state, &self.state_secret));
        Ok(url)
    }

    /// Connects an account and returns the address to which the user returns. The address tells how it went.
    pub async fn finish_connecting(&self, user_id: &str, code: Option<&str>, state: Option<&str>) -> String {
        let target = self.destination(signed_state::requested_redirect(state));
        let Some((code, state)) = code.zip(state) else {
            return with_parameter(&target, "error", "oauth_denied");
        };
        match self.connect(user_id, code, state).await {
            Ok(spotify_user_id) => self.console.connected(&target, "spotifyUserId", &spotify_user_id),
            Err(error) => {
                tracing::warn!(%error, "a Spotify account could not be connected");
                with_parameter(&target, "error", error.code())
            }
        }
    }

    async fn connect(&self, user_id: &str, code: &str, state: &str) -> Result<String, ConnectError> {
        let state: State = signed_state::verify(state, &self.state_secret).ok_or(ConnectError::InvalidState)?;
        if state.user_id != user_id {
            return Err(ConnectError::InvalidState);
        }
        let credentials = self.credentials.as_deref().ok_or(AppError::ServiceNotConfigured)?;
        let request = self
            .outbound
            .post(TOKEN_URL)
            .basic_auth(&credentials.client_id, Some(&credentials.client_secret))
            .form(&[
                ("code", code),
                ("redirect_uri", &self.public_url.to(CALLBACK_PATH)),
                ("grant_type", "authorization_code"),
            ]);
        let tokens: Tokens = accepted(request.send().await?).await?;
        let request = self.outbound.get(PROFILE_URL).bearer_auth(&tokens.access_token);
        let profile: Profile = accepted(request.send().await?).await?;
        retry_deadlocks(|| self.store_connection(user_id, &tokens, &profile)).await?;
        Ok(profile.id)
    }

    /// Stores the tokens of an account. If the user has given it a name, it keeps that.
    async fn store_connection(&self, user_id: &str, tokens: &Tokens, profile: &Profile) -> sqlx::Result<()> {
        let now = Timestamp::now();
        let expires_at = now + TimeDelta::seconds(tokens.expires_in);
        let mut transaction = self.begin_for(user_id).await?;
        let existing = sqlx::query_scalar!(
            "SELECT id FROM account WHERE provider_id = ? AND user_id = ? AND account_id = ?",
            PROVIDER,
            user_id,
            profile.id
        )
        .fetch_optional(&mut *transaction)
        .await?;
        let oauth_account_id = existing.unwrap_or_else(|| Uuid::new_v4().to_string());
        sqlx::query!(
            "
            INSERT INTO account (id, account_id, provider_id, user_id, access_token, refresh_token, access_token_expires_at, scope,
                                 created_at, updated_at)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?) AS new
            ON DUPLICATE KEY UPDATE access_token = new.access_token, refresh_token = new.refresh_token,
                                    access_token_expires_at = new.access_token_expires_at, scope = new.scope,
                                    updated_at = new.updated_at
            ",
            oauth_account_id,
            profile.id,
            PROVIDER,
            user_id,
            tokens.access_token,
            tokens.refresh_token,
            expires_at,
            tokens.scope,
            now,
            now
        )
        .execute(&mut *transaction)
        .await?;
        sqlx::query!(
            "
            INSERT INTO spotify_accounts (user_id, spotify_user_id, display_name, email, better_auth_account_id)
            VALUES (?, ?, ?, ?, ?) AS new
            ON DUPLICATE KEY UPDATE display_name = COALESCE(spotify_accounts.display_name, new.display_name), email = new.email,
                                    better_auth_account_id = new.better_auth_account_id, updated_at = ?
            ",
            user_id,
            profile.id,
            profile.display_name,
            profile.email,
            oauth_account_id,
            now
        )
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await
    }
}
