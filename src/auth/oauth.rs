use std::{ops::Not, time::Duration};

use axum::http::{HeaderMap, HeaderValue};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use chrono::TimeDelta;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use url::Url;

use super::{
    Auth, AuthConfig, AuthError, ProviderId,
    provider::{AuthorizationRequest, Profile, Tokens, merged_scopes},
    random,
};
use crate::{
    access::Role,
    error::{is_duplicate, retry_locked},
    site::{Site, SiteAddress},
    time::Timestamp,
};

const STATE_COOKIE: &str = "state";
const STATE_COOKIE_LIFETIME: Duration = Duration::from_mins(5);
/// Holds the state of a sign-in that began on the way to a site, and the name of the site.
const HOST_STATE_COOKIE: &str = "hub.state";
const HOST_STATE_COOKIE_LIFETIME: Duration = Duration::from_mins(10);
const STATE_LIFETIME: TimeDelta = TimeDelta::minutes(10);
const STATE_LENGTH: usize = 32;
const CODE_VERIFIER_LENGTH: usize = 128;
/// The first page of the console that everyone may open.
const START_PATH: &str = "/manage";
pub const BANNED_MESSAGE: &str = "You have been banned from this application. Please contact support if you believe this is an error.";

/// Asks to sign in with a provider.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignInRequest {
    pub provider: ProviderId,
    #[serde(rename = "callbackURL")]
    pub callback_url: Option<String>,
    #[serde(rename = "newUserCallbackURL")]
    pub new_user_callback_url: Option<String>,
    #[serde(rename = "errorCallbackURL")]
    pub error_callback_url: Option<String>,
    #[serde(default)]
    pub scopes: Vec<String>,
    pub login_hint: Option<String>,
}

/// Where to send the user to sign in, and the cookie that proves they started from this browser.
pub struct SignIn {
    pub url: Url,
    pub cookie: HeaderValue,
}

/// Everything about a sign-in that has to survive the visit to the provider. Stored as better-auth stores it.
#[derive(Debug, Deserialize, Serialize)]
struct State {
    #[serde(rename = "callbackURL")]
    callback_url: String,
    #[serde(rename = "codeVerifier")]
    code_verifier: String,
    #[serde(rename = "errorURL", skip_serializing_if = "Option::is_none")]
    error_url: Option<String>,
    #[serde(rename = "newUserURL", skip_serializing_if = "Option::is_none")]
    new_user_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    link: Option<Link>,
    /// Whether the user is on the way to a site. Such a sign-in only finds out who the user is.
    #[serde(rename = "isHandover", default, skip_serializing_if = "Not::not")]
    is_handover: bool,
    #[serde(rename = "expiresAt")]
    expires_at: i64,
}

/// The user to whom the account is added instead of signing in with it.
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Link {
    pub email: String,
    pub user_id: String,
}

/// The parameters with which a provider sends users back.
#[derive(Debug, Default, Deserialize)]
pub struct Callback {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

/// Where users go after returning from a provider, and the cookies to set on the way.
pub struct Arrival {
    pub location: String,
    pub cookies: Vec<HeaderValue>,
}

/// A failure that is explained to users on the page they return to.
struct Failure {
    code: &'static str,
    description: Option<String>,
}

impl From<&'static str> for Failure {
    fn from(code: &'static str) -> Self {
        Self { code, description: None }
    }
}

struct Owner {
    scope: Option<String>,
    account_id: String,
    user_id: String,
    is_email_verified: bool,
    email: String,
}

impl AuthConfig {
    /// Where users go after signing in unless they came from somewhere else.
    fn default_destination(&self) -> String {
        self.console.page(START_PATH).unwrap_or_else(|| self.base_url.to_string())
    }
}

impl Auth {
    /// Starts signing in with a provider.
    pub async fn begin_sign_in(&self, request: SignInRequest) -> Result<SignIn, AuthError> {
        self.begin(request, None).await
    }

    pub async fn begin(&self, request: SignInRequest, link: Option<Link>) -> Result<SignIn, AuthError> {
        self.config.check_redirect(request.callback_url.as_deref(), "callbackURL")?;
        self.config
            .check_redirect(request.error_callback_url.as_deref(), "errorCallbackURL")?;
        self.config
            .check_redirect(request.new_user_callback_url.as_deref(), "newUserCallbackURL")?;
        self.visit_provider(request, link, None).await
    }

    /// Starts signing in on the way to a site. Both addresses are made here, so they need no check.
    pub async fn begin_handover(&self, site: Site, provider: ProviderId, return_url: &Url, error_url: &Url) -> Result<SignIn, AuthError> {
        let request = SignInRequest {
            provider,
            callback_url: Some(return_url.to_string()),
            new_user_callback_url: None,
            error_callback_url: Some(error_url.to_string()),
            scopes: Vec::new(),
            login_hint: None,
        };
        self.visit_provider(request, None, Some(site)).await
    }

    async fn visit_provider(&self, request: SignInRequest, link: Option<Link>, site: Option<Site>) -> Result<SignIn, AuthError> {
        let credentials = self.config.credentials(request.provider).ok_or(AuthError::ProviderNotFound)?;

        let expires_at = Timestamp::now() + STATE_LIFETIME;
        let state = random::url_safe(STATE_LENGTH);
        let data = State {
            callback_url: request.callback_url.unwrap_or_else(|| self.config.default_destination()),
            code_verifier: random::url_safe(CODE_VERIFIER_LENGTH),
            error_url: request.error_callback_url,
            new_user_url: request.new_user_callback_url,
            link,
            is_handover: site.is_some(),
            expires_at: expires_at.millis(),
        };
        sqlx::query!(
            "INSERT INTO verification (id, identifier, value, expires_at) VALUES (?, ?, ?, ?)",
            random::id(),
            state_identifier(&state),
            serde_json::to_string(&data).expect("the state consists of plain values"),
            expires_at
        )
        .execute(&self.pool)
        .await?;

        let url = request.provider.authorization_url(
            credentials,
            &AuthorizationRequest {
                state: &state,
                code_challenge: &BASE64_URL_SAFE_NO_PAD.encode(Sha256::digest(&data.code_verifier)),
                redirect_uri: &self.redirect_uri(request.provider),
                extra_scopes: &request.scopes,
                login_hint: request.login_hint.as_deref(),
                is_basic: site.is_some(),
            },
        );
        let cookie = if let Some(site) = site {
            let value = format!("{state}.{}", site.name());
            self.config
                .signed_host_cookie_header(HOST_STATE_COOKIE, &value, HOST_STATE_COOKIE_LIFETIME)
        } else {
            self.config.signed_cookie_header(STATE_COOKIE, &state, Some(STATE_COOKIE_LIFETIME))
        };
        Ok(SignIn { url, cookie })
    }

    /// Finishes what [`Auth::begin`] started once the provider sends the user back.
    pub async fn finish(&self, provider: &str, callback: Callback, headers: &HeaderMap) -> Result<Arrival, AuthError> {
        let default_error_url = self.config.endpoint("/error").to_string();
        let Some(state) = callback.state.as_deref() else {
            return Ok(Arrival::failed(&default_error_url, &"state_not_found".into(), Vec::new()));
        };
        let handover = self.config.signed_host_cookie(headers, HOST_STATE_COOKIE);
        let handover = handover.as_deref().and_then(|value| value.split_once('.'));
        let Some(data) = self.find_state(state).await? else {
            // Whoever opens this address again still gets to the site, which knows whether they are signed in by now.
            let site = handover
                .filter(|(started, _)| *started == state)
                .and_then(|(_, site)| site.parse().ok());
            let site_url = site
                .and_then(|site| self.config.sites.at(site))
                .map(SiteAddress::handover_failure_page);
            let error_url = site_url.map_or(default_error_url, |url| url.to_string());
            return Ok(Arrival::failed(&error_url, &"state_mismatch".into(), Vec::new()));
        };
        let error_url = data.error_url.clone().unwrap_or(default_error_url);
        let is_handover = data.is_handover;
        let started = if is_handover {
            handover.map(|(started, _)| started.to_owned())
        } else {
            self.config.signed_cookie(headers, STATE_COOKIE)
        };
        if started.as_deref() != Some(state) {
            return Ok(Arrival::failed(&error_url, &"state_mismatch".into(), Vec::new()));
        }

        sqlx::query!("DELETE FROM verification WHERE identifier = ?", state_identifier(state))
            .execute(&self.pool)
            .await?;
        // The state no longer counts. The browser keeps the one of a handover for a while, because it names the site.
        let mut cookies = Vec::new();
        if !is_handover {
            cookies.push(self.config.expired_cookie_header(STATE_COOKIE));
        }
        match self.complete(provider, callback, data, headers).await? {
            Ok((location, session_token)) => {
                if let Some(token) = session_token {
                    cookies.extend(self.hand_over_session(headers, &token, is_handover).await?);
                }
                Ok(Arrival { location, cookies })
            }
            Err(failure) => Ok(Arrival::failed(&error_url, &failure, cookies)),
        }
    }

    /// Returns where to go next and, unless an account was linked, the token of the new session.
    async fn complete(
        &self,
        provider: &str,
        callback: Callback,
        state: State,
        headers: &HeaderMap,
    ) -> Result<Result<(String, Option<String>), Failure>, AuthError> {
        if state.expires_at < Timestamp::now().millis() {
            return Ok(Err("state_mismatch".into()));
        }
        if let Some(error) = callback.error {
            return Ok(Err(Failure {
                code: known_provider_error(&error),
                description: callback.error_description,
            }));
        }
        let Some(code) = callback.code else {
            return Ok(Err("no_code".into()));
        };
        let provider = ProviderId::parse(provider).and_then(|provider| Some((provider, self.config.credentials(provider)?)));
        let Some((provider, credentials)) = provider else {
            return Ok(Err("oauth_provider_not_found".into()));
        };

        let redirect_uri = self.redirect_uri(provider);
        let tokens = match self
            .exchange_code(provider, credentials, &code, &state.code_verifier, &redirect_uri)
            .await
        {
            Ok(tokens) => tokens,
            Err(error) => {
                tracing::warn!(%error, provider = provider.as_str(), "exchanging an authorization code failed");
                return Ok(Err("invalid_code".into()));
            }
        };
        let mut profile = match self.fetch_profile(provider, &tokens).await {
            Ok(profile) => profile,
            Err(error) => {
                tracing::warn!(%error, provider = provider.as_str(), "fetching a profile failed");
                return Ok(Err("unable_to_get_user_info".into()));
            }
        };
        profile.email = profile.email.map(|email| email.to_lowercase());

        if let Some(link) = state.link {
            return Ok(self
                .link_account(provider, &profile, &tokens, &link)
                .await?
                .map(|()| (state.callback_url, None)));
        }
        // Those of a handover allow less than the ones that the mail and the drive may have stored.
        let tokens = (!state.is_handover).then_some(&tokens);
        let (user_id, is_new) = match self.resolve_user(provider, &profile, tokens).await? {
            Ok(resolved) => resolved,
            Err(failure) => return Ok(Err(failure)),
        };
        if self.is_banned(&user_id).await? {
            return Ok(Err(Failure {
                code: "BANNED_USER",
                description: Some(BANNED_MESSAGE.to_owned()),
            }));
        }
        let token = self.create_session(&user_id, headers).await?;
        let location = state.new_user_url.filter(|_| is_new).unwrap_or(state.callback_url);
        Ok(Ok((location, Some(token))))
    }

    /// Finds the user an identity belongs to, or creates one. Returns whether the user is new.
    async fn resolve_user(
        &self,
        provider: ProviderId,
        profile: &Profile,
        tokens: Option<&Tokens>,
    ) -> Result<Result<(String, bool), Failure>, AuthError> {
        let Some(email) = &profile.email else {
            return Ok(Err("email_not_found".into()));
        };
        if let Some(id) = self.update_owner(email, provider, profile, tokens).await? {
            return Ok(Ok((id, false)));
        }

        let is_taken = sqlx::query_scalar!(r#"SELECT EXISTS (SELECT 1 FROM user WHERE email = ?) AS "is_taken!: bool""#, email)
            .fetch_one(&self.pool)
            .await?;
        if !is_taken {
            match retry_locked(|| self.create_user(email, provider, profile, tokens)).await {
                Ok(id) => return Ok(Ok((id, true))),
                Err(error) if is_duplicate(&error) => {}
                Err(error) => return Err(error.into()),
            }
        }
        // Another request may have created the user in the meantime.
        let owner = self.update_owner(email, provider, profile, tokens).await?;
        Ok(owner.map(|id| (id, false)).ok_or_else(|| "account_not_linked".into()))
    }

    /// Finds the user an identity belongs to and stores what the provider said about them.
    async fn update_owner(
        &self,
        email: &str,
        provider: ProviderId,
        profile: &Profile,
        tokens: Option<&Tokens>,
    ) -> Result<Option<String>, AuthError> {
        let Some(owner) = self.find_owner(provider, &profile.account_id).await? else {
            return Ok(None);
        };
        if let Some(tokens) = tokens {
            // The scopes only change when users link the account again. A handover leaves an account without any.
            let first_scopes = tokens.scope.as_deref().filter(|_| owner.scope.is_none());
            self.update_tokens(&owner.account_id, tokens, first_scopes).await?;
        }
        if profile.is_email_verified && !owner.is_email_verified && owner.email == email {
            self.mark_email_verified(&owner.user_id).await?;
        }
        Ok(Some(owner.user_id))
    }

    async fn create_user(&self, email: &str, provider: ProviderId, profile: &Profile, tokens: Option<&Tokens>) -> sqlx::Result<String> {
        let id = random::id();
        let mut transaction = self.pool.begin().await?;
        sqlx::query!(
            "INSERT INTO user (id, name, email, email_verified, image, role) VALUES (?, ?, ?, ?, ?, ?)",
            id,
            profile.name,
            email,
            profile.is_email_verified,
            profile.image,
            Role::User.name()
        )
        .execute(&mut *transaction)
        .await?;
        let tokens = tokens.unwrap_or(&Tokens::NONE);
        insert_account(&mut *transaction, &id, provider, &profile.account_id, tokens).await?;
        transaction.commit().await?;
        Ok(id)
    }

    async fn link_account(
        &self,
        provider: ProviderId,
        profile: &Profile,
        tokens: &Tokens,
        link: &Link,
    ) -> Result<Result<(), Failure>, AuthError> {
        if !profile.is_email_verified {
            return Ok(Err("unable_to_link_account".into()));
        }
        if profile.email.as_deref() != Some(link.email.to_lowercase().as_str()) {
            return Ok(Err("email_doesn't_match".into()));
        }
        let mut owner = self.find_owner(provider, &profile.account_id).await?;
        if owner.is_none() {
            match insert_account(&self.pool, &link.user_id, provider, &profile.account_id, tokens).await {
                Ok(()) => return Ok(Ok(())),
                // Another request has just linked the account.
                Err(error) if is_duplicate(&error) => owner = self.find_owner(provider, &profile.account_id).await?,
                Err(error) => return Err(error.into()),
            }
        }
        match owner {
            Some(owner) if owner.user_id == link.user_id => {
                let scopes = merged_scopes(
                    owner.scope.as_deref().unwrap_or_default(),
                    tokens.scope.as_deref().unwrap_or_default(),
                );
                let scopes = Some(scopes.as_str()).filter(|scopes| !scopes.is_empty());
                self.update_tokens(&owner.account_id, tokens, scopes).await?;
                Ok(Ok(()))
            }
            Some(_) => Ok(Err("account_already_linked_to_different_user".into())),
            None => Ok(Err("unable_to_link_account".into())),
        }
    }

    /// The first user to have linked an account owns it.
    async fn find_owner(&self, provider: ProviderId, account_id: &str) -> Result<Option<Owner>, AuthError> {
        Ok(sqlx::query_as!(
            Owner,
            r#"SELECT account.scope, account.id AS account_id, user.id AS user_id, user.email, user.email_verified AS "is_email_verified: bool"
               FROM account JOIN user ON user.id = account.user_id
               WHERE account.account_id = ? AND account.provider_id = ?
               ORDER BY account.created_at, account.id LIMIT 1"#,
            account_id,
            provider.as_str()
        )
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Stores new tokens. Providers do not repeat a refresh token that is still valid, so missing ones are kept, as are the scopes.
    pub async fn update_tokens(&self, account_id: &str, tokens: &Tokens, scopes: Option<&str>) -> Result<(), AuthError> {
        sqlx::query!(
            "UPDATE account
             SET access_token = COALESCE(?, access_token), refresh_token = COALESCE(?, refresh_token),
                 id_token = COALESCE(?, id_token), access_token_expires_at = COALESCE(?, access_token_expires_at),
                 refresh_token_expires_at = COALESCE(?, refresh_token_expires_at), scope = COALESCE(?, scope), updated_at = ?
             WHERE id = ?",
            tokens.access_token,
            tokens.refresh_token,
            tokens.id_token,
            tokens.access_token_expires_at,
            tokens.refresh_token_expires_at,
            scopes,
            Timestamp::now(),
            account_id
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn mark_email_verified(&self, user_id: &str) -> Result<(), AuthError> {
        sqlx::query!(
            "UPDATE user SET email_verified = TRUE, updated_at = ? WHERE id = ?",
            Timestamp::now(),
            user_id
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Checks whether a user is banned, lifting bans that have run out.
    pub async fn is_banned(&self, user_id: &str) -> Result<bool, AuthError> {
        let user = sqlx::query!(r#"SELECT banned AS "banned: bool", ban_expires FROM user WHERE id = ?"#, user_id)
            .fetch_one(&self.pool)
            .await?;
        if user.banned != Some(true) {
            return Ok(false);
        }
        let now = Timestamp::now();
        if user.ban_expires.is_none_or(|ends_at| ends_at >= now) {
            return Ok(true);
        }
        sqlx::query!(
            "UPDATE user SET banned = FALSE, ban_reason = NULL, ban_expires = NULL, updated_at = ? WHERE id = ?",
            now,
            user_id
        )
        .execute(&self.pool)
        .await?;
        Ok(false)
    }

    async fn find_state(&self, state: &str) -> Result<Option<State>, AuthError> {
        let value = sqlx::query_scalar!("SELECT value FROM verification WHERE identifier = ?", state_identifier(state))
            .fetch_optional(&self.pool)
            .await?;
        Ok(value.and_then(|value| serde_json::from_str(&value).ok()))
    }

    fn redirect_uri(&self, provider: ProviderId) -> Url {
        self.config.endpoint(&format!("/callback/{}", provider.as_str()))
    }
}

async fn insert_account<'e>(
    executor: impl sqlx::MySqlExecutor<'e>,
    user_id: &str,
    provider: ProviderId,
    account_id: &str,
    tokens: &Tokens,
) -> sqlx::Result<()> {
    let now = Timestamp::now();
    sqlx::query!(
        "INSERT INTO account (id, account_id, provider_id, user_id, access_token, refresh_token, id_token, access_token_expires_at,
                              refresh_token_expires_at, scope, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        random::id(),
        account_id,
        provider.as_str(),
        user_id,
        tokens.access_token,
        tokens.refresh_token,
        tokens.id_token,
        tokens.access_token_expires_at,
        tokens.refresh_token_expires_at,
        tokens.scope,
        now,
        now
    )
    .execute(executor)
    .await?;
    Ok(())
}

fn state_identifier(state: &str) -> String {
    format!("auth-state:{state}")
}

/// Passes on the errors defined by OAuth and hides anything else, since the value comes from the address bar.
fn known_provider_error(error: &str) -> &'static str {
    const KNOWN: [&str; 6] = [
        "access_denied",
        "invalid_request",
        "invalid_scope",
        "server_error",
        "temporarily_unavailable",
        "unauthorized_client",
    ];
    KNOWN.into_iter().find(|known| *known == error).unwrap_or("oauth_error")
}

impl Arrival {
    fn failed(url: &str, failure: &Failure, cookies: Vec<HeaderValue>) -> Self {
        let mut query = url::form_urlencoded::Serializer::new(String::new());
        query.append_pair("error", failure.code);
        if let Some(description) = &failure.description {
            query.append_pair("error_description", description);
        }
        let separator = if url.contains('?') { '&' } else { '?' };
        Self {
            location: format!("{url}{separator}{}", query.finish()),
            cookies,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{auth::config::tests::config, console::Console};

    #[test]
    fn sends_users_to_the_console_once_there_is_one() {
        let mut config = config();
        assert_eq!(config.default_destination(), "https://api.example.test/");
        config.console = Console::new(Some("https://example.test".parse().unwrap()));
        assert_eq!(config.default_destination(), "https://example.test/manage");
    }

    #[test]
    fn explains_failures_in_the_address() {
        let failure = Failure {
            code: "access_denied",
            description: Some("no & never".to_owned()),
        };
        let arrival = Arrival::failed("https://a.test/x?from=login", &failure, Vec::new());
        assert_eq!(
            arrival.location,
            "https://a.test/x?from=login&error=access_denied&error_description=no+%26+never"
        );
        assert_eq!(Arrival::failed("/x", &"no_code".into(), Vec::new()).location, "/x?error=no_code");
    }

    #[test]
    fn reads_the_state_stored_by_better_auth() {
        let stored = r#"{"callbackURL":"https://a.test","codeVerifier":"v","expiresAt":1,"oauthState":"s","link":{"email":"e","userId":"u","encryptedSessionToken":"t"}}"#;
        let state: State = serde_json::from_str(stored).unwrap();
        assert_eq!(
            (state.callback_url.as_str(), state.link.unwrap().user_id.as_str()),
            ("https://a.test", "u")
        );
    }
}
