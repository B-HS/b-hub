use std::collections::BTreeSet;

use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use chrono::TimeDelta;
use reqwest::header::ACCEPT;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use url::Url;

use super::{Auth, ProviderCredentials};
use crate::time::Timestamp;

const GITHUB_SCOPES: [&str; 2] = ["read:user", "user:email"];
const GOOGLE_SCOPES: [&str; 3] = ["email", "profile", "openid"];
const USER_AGENT: &str = "better-auth";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderId {
    Github,
    Google,
}

/// What a provider hands out for an authorization code.
#[derive(Debug, Default)]
pub struct Tokens {
    pub access_token: Option<String>,
    pub refresh_token: Option<String>,
    pub id_token: Option<String>,
    pub access_token_expires_at: Option<Timestamp>,
    pub refresh_token_expires_at: Option<Timestamp>,
    /// Granted permissions, separated by commas.
    pub scope: Option<String>,
}

impl Tokens {
    /// For users who only showed who they are.
    pub const NONE: Self = Self {
        access_token: None,
        refresh_token: None,
        id_token: None,
        access_token_expires_at: None,
        refresh_token_expires_at: None,
        scope: None,
    };
}

/// Who a provider says the user is.
#[derive(Debug, PartialEq)]
pub struct Profile {
    pub account_id: String,
    pub name: String,
    pub email: Option<String>,
    pub is_email_verified: bool,
    pub image: Option<String>,
}

/// Details of the page on which the user grants access.
pub struct AuthorizationRequest<'a> {
    pub state: &'a str,
    pub code_challenge: &'a str,
    pub redirect_uri: &'a Url,
    pub extra_scopes: &'a [String],
    pub login_hint: Option<&'a str>,
    /// Whether the user only signs in. The provider then does not ask for more, nor for access while the user is away.
    pub is_basic: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum ProviderError {
    #[error("the request failed: {0}")]
    Request(#[from] reqwest::Error),
    #[error("the provider refused: {0}")]
    Refused(String),
    #[error("the profile is unreadable")]
    UnreadableProfile,
    #[error("the identity token is unreadable")]
    InvalidIdToken,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: Option<String>,
    refresh_token: Option<String>,
    id_token: Option<String>,
    expires_in: Option<i64>,
    refresh_token_expires_in: Option<i64>,
    scope: Option<String>,
    error: Option<String>,
}

#[derive(Deserialize)]
struct GithubUser {
    id: u64,
    login: Option<String>,
    name: Option<String>,
    email: Option<String>,
    avatar_url: Option<String>,
}

#[derive(Deserialize)]
struct GithubEmail {
    email: String,
    primary: bool,
    verified: bool,
}

#[derive(Deserialize)]
struct GoogleClaims {
    sub: String,
    name: Option<String>,
    email: Option<String>,
    #[serde(default)]
    email_verified: bool,
    picture: Option<String>,
}

impl ProviderId {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Github => "github",
            Self::Google => "google",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        [Self::Github, Self::Google].into_iter().find(|provider| provider.as_str() == name)
    }

    fn token_endpoint(self) -> &'static str {
        match self {
            Self::Github => "https://github.com/login/oauth/access_token",
            Self::Google => "https://oauth2.googleapis.com/token",
        }
    }

    pub fn authorization_url(self, credentials: &ProviderCredentials, request: &AuthorizationRequest) -> Url {
        let (endpoint, scopes): (_, &[&str]) = match self {
            Self::Github => ("https://github.com/login/oauth/authorize", &GITHUB_SCOPES),
            Self::Google => ("https://accounts.google.com/o/oauth2/v2/auth", &GOOGLE_SCOPES),
        };
        let more = credentials.scopes.iter().chain(request.extra_scopes).filter(|_| !request.is_basic);
        let scopes: Vec<_> = scopes.iter().copied().chain(more.map(String::as_str)).collect();
        let needs_consent = self == Self::Google && !request.is_basic;

        let mut url = Url::parse(endpoint).expect("the endpoints are valid addresses");
        let mut query = url.query_pairs_mut();
        query
            .append_pair("response_type", "code")
            .append_pair("client_id", &credentials.client_id)
            .append_pair("state", request.state)
            .append_pair("scope", &scopes.join(" "))
            .append_pair("redirect_uri", request.redirect_uri.as_str());
        if let Some(login_hint) = request.login_hint {
            query.append_pair("login_hint", login_hint);
        }
        if needs_consent {
            query.append_pair("prompt", "consent").append_pair("access_type", "offline");
        }
        query
            .append_pair("code_challenge_method", "S256")
            .append_pair("code_challenge", request.code_challenge);
        if needs_consent {
            query.append_pair("include_granted_scopes", "true");
        }
        drop(query);
        url
    }
}

/// Adds scopes to those that were granted before, because providers only name the latest ones.
pub fn merged_scopes(granted: &str, added: &str) -> String {
    let mut seen = BTreeSet::new();
    let scopes = granted.split([',', ' ']).chain(added.split([',', ' ']));
    let scopes: Vec<_> = scopes.filter(|scope| !scope.is_empty() && seen.insert(*scope)).collect();
    scopes.join(",")
}

impl From<TokenResponse> for Tokens {
    fn from(response: TokenResponse) -> Self {
        let in_seconds = |seconds: i64| Timestamp::now() + TimeDelta::seconds(seconds);
        Self {
            access_token: response.access_token,
            refresh_token: response.refresh_token,
            id_token: response.id_token,
            access_token_expires_at: response.expires_in.map(in_seconds),
            refresh_token_expires_at: response.refresh_token_expires_in.map(in_seconds),
            scope: response.scope.map(|scope| scope.replace(' ', ",")),
        }
    }
}

impl From<GoogleClaims> for Profile {
    fn from(claims: GoogleClaims) -> Self {
        Self {
            account_id: claims.sub,
            name: claims.name.unwrap_or_default(),
            email: claims.email,
            is_email_verified: claims.email_verified,
            image: claims.picture,
        }
    }
}

impl GithubUser {
    fn into_profile(self, emails: &[GithubEmail]) -> Profile {
        let non_empty = |text: Option<String>| text.filter(|text| !text.is_empty());
        let main_email = emails.iter().find(|email| email.primary).or_else(|| emails.first());
        let email = non_empty(self.email).or_else(|| main_email.map(|email| email.email.clone()));
        Profile {
            account_id: self.id.to_string(),
            name: non_empty(self.name).or(self.login).unwrap_or_default(),
            is_email_verified: emails
                .iter()
                .any(|candidate| candidate.verified && Some(&candidate.email) == email.as_ref()),
            email,
            image: self.avatar_url,
        }
    }
}

impl Auth {
    pub async fn exchange_code(
        &self,
        provider: ProviderId,
        credentials: &ProviderCredentials,
        code: &str,
        code_verifier: &str,
        redirect_uri: &Url,
    ) -> Result<Tokens, ProviderError> {
        let form = [
            ("grant_type", "authorization_code"),
            ("code", code),
            ("code_verifier", code_verifier),
            ("redirect_uri", redirect_uri.as_str()),
            ("client_id", &credentials.client_id),
            ("client_secret", &credentials.client_secret),
        ];
        self.request_tokens(provider, &form).await
    }

    pub async fn refresh_tokens(
        &self,
        provider: ProviderId,
        credentials: &ProviderCredentials,
        refresh_token: &str,
    ) -> Result<Tokens, ProviderError> {
        let form = [
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
            ("client_id", &credentials.client_id),
            ("client_secret", &credentials.client_secret),
        ];
        let tokens = self.request_tokens(provider, &form).await?;
        if tokens.access_token.as_deref().is_none_or(str::is_empty) {
            return Err(ProviderError::Refused("no access token".to_owned()));
        }
        Ok(tokens)
    }

    async fn request_tokens(&self, provider: ProviderId, form: &[(&str, &str)]) -> Result<Tokens, ProviderError> {
        let response = self
            .outbound
            .post(provider.token_endpoint())
            .header(ACCEPT, "application/json")
            .form(form)
            .send()
            .await?;
        let response: TokenResponse = response.error_for_status()?.json().await?;
        match response.error {
            Some(error) => Err(ProviderError::Refused(error)),
            None => Ok(response.into()),
        }
    }

    pub async fn fetch_profile(&self, provider: ProviderId, tokens: &Tokens) -> Result<Profile, ProviderError> {
        let (profile, _) = self.fetch_identity(provider, tokens).await?;
        Ok(profile)
    }

    /// Returns who a user is, together with everything the provider says about them.
    pub async fn fetch_identity(&self, provider: ProviderId, tokens: &Tokens) -> Result<(Profile, Value), ProviderError> {
        match provider {
            ProviderId::Github => {
                let token = tokens.access_token.as_deref().unwrap_or_default();
                let (mut data, emails) = tokio::try_join!(
                    self.fetch_github::<Value>("https://api.github.com/user", token),
                    self.fetch_github::<Vec<GithubEmail>>("https://api.github.com/user/emails", token)
                )?;
                let user = GithubUser::deserialize(&data).map_err(|_| ProviderError::UnreadableProfile)?;
                let profile = user.into_profile(&emails);
                data["email"] = profile.email.clone().into();
                Ok((profile, data))
            }
            ProviderId::Google => {
                let token = tokens.id_token.as_deref().ok_or(ProviderError::InvalidIdToken)?;
                let data: Value = read_claims(token)?;
                let claims = GoogleClaims::deserialize(&data).map_err(|_| ProviderError::InvalidIdToken)?;
                Ok((claims.into(), data))
            }
        }
    }

    async fn fetch_github<T: DeserializeOwned>(&self, url: &str, token: &str) -> Result<T, ProviderError> {
        let response = self
            .outbound
            .get(url)
            .bearer_auth(token)
            .header(reqwest::header::USER_AGENT, USER_AGENT)
            .send()
            .await?;
        Ok(response.error_for_status()?.json().await?)
    }
}

/// Reads an identity token that was received directly from the provider over TLS, which makes its signature redundant.
fn read_claims<T: DeserializeOwned>(token: &str) -> Result<T, ProviderError> {
    let payload = token.split('.').nth(1).ok_or(ProviderError::InvalidIdToken)?;
    let payload = BASE64_URL_SAFE_NO_PAD.decode(payload).map_err(|_| ProviderError::InvalidIdToken)?;
    serde_json::from_slice(&payload).map_err(|_| ProviderError::InvalidIdToken)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn github_user(email: Option<&str>, name: Option<&str>) -> GithubUser {
        GithubUser {
            id: 1,
            login: Some("login".to_owned()),
            name: name.map(str::to_owned),
            email: email.map(str::to_owned),
            avatar_url: None,
        }
    }

    fn github_email(email: &str, primary: bool, verified: bool) -> GithubEmail {
        GithubEmail {
            email: email.to_owned(),
            primary,
            verified,
        }
    }

    #[test]
    fn prefers_the_public_email_and_checks_that_it_is_verified() {
        let emails = [github_email("a@x", true, true), github_email("b@x", false, false)];
        let profile = github_user(Some("b@x"), None).into_profile(&emails);
        assert_eq!((profile.email.as_deref(), profile.is_email_verified), (Some("b@x"), false));

        let profile = github_user(None, Some("")).into_profile(&emails);
        assert_eq!((profile.email.as_deref(), profile.is_email_verified), (Some("a@x"), true));
        assert_eq!(profile.name, "login");
        assert_eq!(github_user(None, None).into_profile(&[]).email, None);
    }

    #[test]
    fn keeps_scopes_that_were_granted_before() {
        assert_eq!(merged_scopes("openid,email", "email drive openid"), "openid,email,drive");
        assert_eq!(merged_scopes("", "a b"), "a,b");
    }

    #[test]
    fn reads_google_claims() {
        let payload = BASE64_URL_SAFE_NO_PAD.encode(r#"{"sub":"1","name":"이름","email":"a@x","email_verified":true}"#);
        let profile = Profile::from(read_claims::<GoogleClaims>(&format!("header.{payload}.signature")).unwrap());
        assert_eq!(
            (profile.account_id.as_str(), profile.name.as_str(), profile.is_email_verified),
            ("1", "이름", true)
        );
        assert!(read_claims::<GoogleClaims>("garbage").is_err());
    }
}
