use axum::{
    Json, Router,
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode, Uri},
    routing::{get, post},
};
use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize, de::IgnoredAny};
use serde_json::Value;

use crate::{
    Auth, AuthError, ProviderId,
    error::Refusal,
    provider::Tokens,
    router::{parse, parse_query},
    session::serialize_optional_millis,
};

/// Tokens that end sooner are renewed before they are handed out.
const MIN_REMAINING_LIFETIME: TimeDelta = TimeDelta::seconds(5);

const fn refusal(code: &'static str, message: &'static str) -> Refusal {
    Refusal::new(StatusCode::BAD_REQUEST, code, message)
}

/// The endpoints with which users get at the tokens of their linked accounts.
pub(crate) fn router() -> Router<Auth> {
    Router::new()
        .route("/get-access-token", post(show_token))
        .route("/refresh-token", post(renew_token))
        .route("/account-info", get(show_account))
}

/// Chooses one of the linked accounts. The user always comes from the session.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Selection {
    account_id: String,
    #[serde(rename = "userId")]
    _user_id: Option<IgnoredAny>,
}

struct Account {
    id: String,
    provider_id: String,
    account_id: String,
    access_token: Option<String>,
    refresh_token: Option<String>,
    id_token: Option<String>,
    access_token_expires_at: Option<DateTime<Utc>>,
    refresh_token_expires_at: Option<DateTime<Utc>>,
    scope: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AccessToken {
    access_token: String,
    #[serde(skip_serializing_if = "Option::is_none", serialize_with = "serialize_optional_millis")]
    access_token_expires_at: Option<DateTime<Utc>>,
    scopes: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    id_token: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RenewedTokens {
    access_token: Option<String>,
    refresh_token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", serialize_with = "serialize_optional_millis")]
    access_token_expires_at: Option<DateTime<Utc>>,
    #[serde(serialize_with = "serialize_optional_millis")]
    refresh_token_expires_at: Option<DateTime<Utc>>,
    scope: Option<String>,
    id_token: Option<String>,
    provider_id: String,
    account_id: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AccountInfo {
    user: Identity,
    /// Everything the provider says about the user.
    data: Value,
    account: AccountName,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Identity {
    name: String,
    email: Option<String>,
    image: Option<String>,
    email_verified: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AccountName {
    id: String,
    provider_id: String,
    account_id: String,
}

impl Account {
    fn provider(&self) -> Result<ProviderId, Refusal> {
        ProviderId::parse(&self.provider_id).ok_or_else(|| Refusal::unsupported_provider(&self.provider_id))
    }

    fn needs_renewal(&self) -> bool {
        self.refresh_token.is_some()
            && self
                .access_token_expires_at
                .is_some_and(|expires_at| expires_at - Utc::now() < MIN_REMAINING_LIFETIME)
    }
}

impl Auth {
    async fn selected_account(&self, headers: &HeaderMap, selection: &Selection) -> Result<Account, AuthError> {
        let current = self.require_session(headers).await?;
        sqlx::query_as!(
            Account,
            "
            SELECT id, provider_id, account_id, access_token, refresh_token, id_token, access_token_expires_at, refresh_token_expires_at, scope
            FROM account
            WHERE id = ? AND user_id = ?
            ",
            selection.account_id,
            current.user.id
        )
        .fetch_optional(&self.pool)
        .await?
        .ok_or(AuthError::AccountNotFound)
    }

    /// Exchanges the refresh token of an account and stores what comes back.
    async fn renew(&self, account: &Account, provider: ProviderId, refresh_token: &str, refusal: Refusal) -> Result<Tokens, AuthError> {
        let Some(credentials) = self.config.credentials(provider) else {
            return Err(Refusal::unsupported_provider(&account.provider_id).into());
        };
        match self.refresh_tokens(provider, credentials, refresh_token).await {
            Ok(tokens) => {
                self.update_tokens(&account.id, &tokens).await?;
                Ok(tokens)
            }
            Err(error) => {
                tracing::warn!(%error, provider = provider.as_str(), "the tokens of an account could not be renewed");
                Err(refusal.into())
            }
        }
    }

    /// Returns a token that can still be used, renewing it if necessary.
    async fn valid_token(&self, account: &Account) -> Result<AccessToken, AuthError> {
        let provider = account.provider()?;
        let renewed = match &account.refresh_token {
            Some(refresh_token) if account.needs_renewal() => {
                let refusal = refusal("FAILED_TO_GET_ACCESS_TOKEN", "Failed to get a valid access token");
                self.renew(account, provider, refresh_token, refusal).await?
            }
            _ => Tokens::default(),
        };
        let scope = account.scope.as_deref().unwrap_or_default();
        Ok(AccessToken {
            access_token: renewed.access_token.or(account.access_token.clone()).unwrap_or_default(),
            access_token_expires_at: renewed.access_token_expires_at.or(account.access_token_expires_at),
            scopes: scope
                .split([',', ' '])
                .filter(|scope| !scope.is_empty())
                .map(str::to_owned)
                .collect(),
            id_token: renewed.id_token.or(account.id_token.clone()),
        })
    }
}

async fn show_token(State(auth): State<Auth>, headers: HeaderMap, body: Bytes) -> Result<Json<AccessToken>, AuthError> {
    let account = auth.selected_account(&headers, &parse(&body)?).await?;
    Ok(Json(auth.valid_token(&account).await?))
}

async fn renew_token(State(auth): State<Auth>, headers: HeaderMap, body: Bytes) -> Result<Json<RenewedTokens>, AuthError> {
    let account = auth.selected_account(&headers, &parse(&body)?).await?;
    let provider = account.provider()?;
    let refresh_token = account
        .refresh_token
        .as_deref()
        .ok_or(refusal("REFRESH_TOKEN_NOT_FOUND", "Refresh token not found"))?;
    let refusal = refusal("FAILED_TO_REFRESH_ACCESS_TOKEN", "Failed to refresh access token");
    let renewed = auth.renew(&account, provider, refresh_token, refusal).await?;
    Ok(Json(RenewedTokens {
        access_token: renewed.access_token,
        refresh_token: renewed.refresh_token.or(account.refresh_token),
        access_token_expires_at: renewed.access_token_expires_at,
        refresh_token_expires_at: renewed.refresh_token_expires_at.or(account.refresh_token_expires_at),
        scope: account.scope,
        id_token: renewed.id_token.or(account.id_token),
        provider_id: account.provider_id,
        account_id: account.id,
    }))
}

async fn show_account(State(auth): State<Auth>, headers: HeaderMap, uri: Uri) -> Result<Json<AccountInfo>, AuthError> {
    let account = auth.selected_account(&headers, &parse_query(&uri)?).await?;
    let provider = account.provider()?;
    let token = auth.valid_token(&account).await?;
    if token.access_token.is_empty() {
        return Err(refusal("ACCESS_TOKEN_NOT_FOUND", "Access token not found").into());
    }
    let tokens = Tokens {
        access_token: Some(token.access_token),
        id_token: token.id_token,
        ..Tokens::default()
    };
    let (profile, data) = auth.fetch_identity(provider, &tokens).await.map_err(|error| {
        tracing::warn!(%error, provider = provider.as_str(), "a provider did not say who a user is");
        Refusal::new(StatusCode::UNAUTHORIZED, "FAILED_TO_GET_USER_INFO", "Failed to get user info")
    })?;
    Ok(Json(AccountInfo {
        user: Identity {
            name: profile.name,
            email: profile.email,
            image: profile.image,
            email_verified: profile.is_email_verified,
        },
        data,
        account: AccountName {
            id: account.id,
            provider_id: account.provider_id,
            account_id: account.account_id,
        },
    }))
}
