use chrono::TimeDelta;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use url::Url;
use uuid::Uuid;

use super::Spotify;
use crate::{
    error::{AppError, Result, is_duplicate, retry_locked},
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
    #[error("the account belongs to another user")]
    TakenAccount,
    #[error("Spotify refused the connection: {0}")]
    Refused(String),
    #[error(transparent)]
    Internal(#[from] AppError),
}

impl ConnectError {
    fn code(&self) -> &'static str {
        match self {
            Self::InvalidState => "SPOTIFY_OAUTH_STATE_INVALID",
            Self::TakenAccount => "SPOTIFY_OAUTH_ACCOUNT_TAKEN",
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
        if retry_locked(|| self.store_connection(user_id, &tokens, &profile)).await? {
            Ok(profile.id)
        } else {
            Err(ConnectError::TakenAccount)
        }
    }

    /// Stores the tokens of an account, unless it belongs to another user. If the user has given it a name, it keeps that.
    async fn store_connection(&self, user_id: &str, tokens: &Tokens, profile: &Profile) -> sqlx::Result<bool> {
        let now = Timestamp::now();
        let expires_at = now + TimeDelta::seconds(tokens.expires_in);
        let mut transaction = self.begin_for(user_id).await?;
        let existing = sqlx::query!(
            "SELECT id, user_id FROM account WHERE provider_id = ? AND account_id = ? ORDER BY user_id = ? DESC LIMIT 1 FOR UPDATE",
            PROVIDER,
            profile.id,
            user_id
        )
        .fetch_optional(&mut *transaction)
        .await?;
        let oauth_account_id = if let Some(account) = existing {
            if account.user_id != user_id {
                return Ok(false);
            }
            sqlx::query!(
                "
                UPDATE account
                SET access_token = ?, refresh_token = COALESCE(?, refresh_token), access_token_expires_at = ?, scope = ?, updated_at = ?
                WHERE id = ?
                ",
                tokens.access_token,
                tokens.refresh_token,
                expires_at,
                tokens.scope,
                now,
                account.id
            )
            .execute(&mut *transaction)
            .await?;
            account.id
        } else {
            let id = Uuid::new_v4().to_string();
            let inserted = sqlx::query!(
                "
                INSERT INTO account (id, account_id, provider_id, user_id, access_token, refresh_token, access_token_expires_at, scope,
                                     created_at, updated_at)
                VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                ",
                id,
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
            .await;
            if inserted.as_ref().is_err_and(is_duplicate) {
                return Ok(false);
            }
            inserted?;
            id
        };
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
        transaction.commit().await?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use futures_util::future::join_all;
    use sqlx::raw_sql;

    use super::*;
    use crate::{PublicUrl, background::Background, console::Console, outbound::Outbound, testing::TestServer};

    const USERS: [&str; 2] = ["compare-user-admin", "compare-user-normal"];

    fn spotify(server: &TestServer) -> Spotify {
        Spotify::new(
            server.database.clone(),
            Background::default(),
            Outbound::new(None),
            None,
            "test-secret",
            PublicUrl::new(&"https://api.example.test".parse().unwrap()),
            Console::default(),
        )
    }

    #[tokio::test]
    async fn an_account_belongs_to_one_user() {
        let server = TestServer::start("spotify_owner").await;
        let spotify = spotify(&server);
        for change in [None, Some("ALTER TABLE account DROP INDEX uq_account_provider_account")] {
            if let Some(change) = change {
                raw_sql(change).execute(&server.database).await.unwrap();
            }
            for round in 0..5 {
                let tokens = Tokens {
                    access_token: "access".to_owned(),
                    refresh_token: None,
                    expires_in: 3600,
                    scope: None,
                };
                let profile = Profile {
                    id: format!("listener-{round}"),
                    display_name: None,
                    email: None,
                };
                let connect = async |user_id| retry_locked(|| spotify.store_connection(user_id, &tokens, &profile)).await;
                let outcomes = join_all([USERS, USERS, USERS].concat().into_iter().map(connect)).await;
                let connected = outcomes.into_iter().filter(|outcome| *outcome.as_ref().unwrap()).count();
                assert_eq!(connected, 3, "{change:?}");
            }
            let accounts = sqlx::query_scalar!("SELECT COUNT(*) FROM account WHERE account_id LIKE 'listener-%'");
            assert_eq!(accounts.fetch_one(&server.database).await.unwrap(), 5, "{change:?}");
            raw_sql("DELETE FROM account WHERE account_id LIKE 'listener-%'")
                .execute(&server.database)
                .await
                .unwrap();
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn keeps_the_refresh_token_that_a_new_connection_does_not_bring() {
        let server = TestServer::start("spotify_reconnect").await;
        let spotify = spotify(&server);
        let profile = Profile {
            id: "listener".to_owned(),
            display_name: None,
            email: None,
        };
        for (refresh_token, stored) in [(Some("first"), "first"), (None, "first"), (Some("second"), "second")] {
            let tokens = Tokens {
                access_token: "access".to_owned(),
                refresh_token: refresh_token.map(str::to_owned),
                expires_in: 3600,
                scope: None,
            };
            assert!(spotify.store_connection(USERS[0], &tokens, &profile).await.unwrap());
            let kept = sqlx::query_scalar!("SELECT refresh_token FROM account WHERE account_id = 'listener'")
                .fetch_one(&server.database)
                .await
                .unwrap();
            assert_eq!(kept.as_deref(), Some(stored));
        }
        server.stop().await;
    }
}
