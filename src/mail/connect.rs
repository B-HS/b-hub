use std::collections::BTreeSet;

use chrono::TimeDelta;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use url::Url;
use uuid::Uuid;

use super::Mail;
use crate::{
    error::{AppError, Result},
    google,
    signed_state::{self, with_parameter},
    time::Timestamp,
};

const AUTHORIZE_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const PROFILE_URL: &str = "https://www.googleapis.com/oauth2/v3/userinfo";
const CALLBACK_PATH: &str = "/api/mail/accounts/connect/google/callback";
const SCOPES: &str = "openid email profile https://www.googleapis.com/auth/gmail.modify https://www.googleapis.com/auth/gmail.send";
const PROVIDER: &str = "google";
/// The page of the console that lists the connected accounts.
const ACCOUNTS_PAGE: &str = "/manage/mail/accounts";

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct State {
    user_id: String,
    /// Where the user returns to after connecting the account.
    redirect: Option<String>,
}

/// Why an account could not be connected. The code is part of the address to which the user returns.
#[derive(Debug, thiserror::Error)]
enum ConnectError {
    #[error("the state is invalid or too old")]
    InvalidState,
    #[error("Google refused the connection: {0}")]
    Refused(String),
    #[error(transparent)]
    Internal(#[from] AppError),
}

impl ConnectError {
    fn code(&self) -> &'static str {
        match self {
            Self::InvalidState => "MAIL_OAUTH_STATE_INVALID",
            Self::Refused(_) => "MAIL_OAUTH_EXCHANGE_FAILED",
            Self::Internal(error) => error.code(),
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
    expires_in: u32,
    #[serde(default)]
    scope: String,
}

#[derive(Deserialize)]
struct Profile {
    sub: String,
    email: String,
}

async fn accepted<T: DeserializeOwned>(response: reqwest::Response) -> Result<T, ConnectError> {
    if !response.status().is_success() {
        return Err(ConnectError::Refused(response.text().await.unwrap_or_default()));
    }
    Ok(response.json().await?)
}

/// Adds scopes to those that were granted before, because Google only names the latest ones.
fn merged_scopes(granted: &str, added: &str) -> String {
    let mut seen = BTreeSet::new();
    let scopes = granted.split([',', ' ']).chain(added.split([',', ' ']));
    let scopes: Vec<_> = scopes.filter(|scope| !scope.is_empty() && seen.insert(*scope)).collect();
    scopes.join(",")
}

impl Mail {
    fn destination(&self, requested: Option<String>) -> String {
        self.console.destination(requested, ACCOUNTS_PAGE, &self.public_url)
    }

    /// Where users go who have to sign in before they can connect an account. There is no such place without a console.
    pub fn sign_in_to_connect(&self, redirect: Option<String>) -> Option<String> {
        self.console.detour(&self.destination(redirect))
    }

    /// Creates the address at which users permit access to their mailbox.
    pub fn authorization_url(&self, user_id: String, redirect: Option<String>) -> Result<Url> {
        let credentials = self.google.as_deref().ok_or(AppError::ServiceNotConfigured)?;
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
            .append_pair("access_type", "offline")
            .append_pair("prompt", "consent")
            .append_pair("include_granted_scopes", "true")
            .append_pair("state", &signed_state::sign(state, &self.state_secret));
        Ok(url)
    }

    /// Connects a mailbox and returns the address to which the user returns. The address tells how it went.
    pub async fn finish_connecting(&self, user_id: &str, code: Option<&str>, state: Option<&str>) -> String {
        let target = self.destination(signed_state::requested_redirect(state));
        let Some((code, state)) = code.zip(state) else {
            return with_parameter(&target, "error", "oauth_denied");
        };
        match self.connect(user_id, code, state).await {
            Ok(email) => self.console.connected(&target, "email", &email),
            Err(error) => {
                tracing::warn!(%error, "a mailbox could not be connected");
                with_parameter(&target, "error", error.code())
            }
        }
    }

    async fn connect(&self, user_id: &str, code: &str, state: &str) -> Result<String, ConnectError> {
        let state: State = signed_state::verify(state, &self.state_secret).ok_or(ConnectError::InvalidState)?;
        if state.user_id != user_id {
            return Err(ConnectError::InvalidState);
        }
        let credentials = self.google.as_deref().ok_or(AppError::ServiceNotConfigured)?;
        let request = self.outbound.post(google::TOKEN_URL).form(&[
            ("code", code),
            ("client_id", &credentials.client_id),
            ("client_secret", &credentials.client_secret),
            ("redirect_uri", &self.public_url.to(CALLBACK_PATH)),
            ("grant_type", "authorization_code"),
        ]);
        let tokens: Tokens = accepted(request.send().await?).await?;
        let request = self.outbound.get(PROFILE_URL).bearer_auth(&tokens.access_token);
        let profile: Profile = accepted(request.send().await?).await?;
        let oauth_account_id = self.store_tokens(user_id, &tokens, &profile.sub).await?;
        let updated = sqlx::query!(
            "UPDATE mail_accounts SET better_auth_account_id = ?, updated_at = ? WHERE user_id = ? AND email = ?",
            oauth_account_id,
            Timestamp::now(),
            user_id,
            profile.email
        )
        .execute(&self.database)
        .await?;
        if updated.rows_affected() == 0 {
            self.create_gmail_account(user_id, profile.email.clone(), oauth_account_id).await?;
        }
        Ok(profile.email)
    }

    async fn store_tokens(&self, user_id: &str, tokens: &Tokens, google_id: &str) -> Result<String, ConnectError> {
        let now = Timestamp::now();
        let expires_at = now + TimeDelta::seconds(tokens.expires_in.into());
        let mut transaction = self.database.begin().await?;
        let existing = sqlx::query!(
            "SELECT id, scope FROM account WHERE provider_id = ? AND user_id = ? AND account_id = ? FOR UPDATE",
            PROVIDER,
            user_id,
            google_id
        )
        .fetch_optional(&mut *transaction)
        .await?;
        let (id, granted) = existing.map_or_else(
            || (Uuid::new_v4().to_string(), String::new()),
            |account| (account.id, account.scope.unwrap_or_default()),
        );
        sqlx::query!(
            "
            INSERT INTO account (id, account_id, provider_id, user_id, access_token, refresh_token, access_token_expires_at, scope,
                                 created_at, updated_at)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?) AS new
            ON DUPLICATE KEY UPDATE access_token = new.access_token, refresh_token = COALESCE(new.refresh_token, account.refresh_token),
                                    access_token_expires_at = new.access_token_expires_at, scope = new.scope,
                                    updated_at = new.updated_at
            ",
            id,
            google_id,
            PROVIDER,
            user_id,
            tokens.access_token,
            tokens.refresh_token,
            expires_at,
            merged_scopes(&granted, &tokens.scope),
            now,
            now
        )
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_scopes_that_were_granted_before() {
        assert_eq!(merged_scopes("openid,email", "email drive openid"), "openid,email,drive");
        assert_eq!(merged_scopes("", "a b"), "a,b");
    }
}
